// SPDX-License-Identifier: GPL-2.0
/*
 * EmberKen kernel hooks for the Darling compatibility layer.
 *
 * The hooks are exposed as ioctls on /dev/emberken_darling:
 *  - CLAIM / RELEASE / QUERY mark the calling task as a Darling task.  Nothing
 *    changes for tasks that never open the device.
 *  - NOTIFY registers an eventfd that gets one counter increment per selected
 *    lifecycle event (new child/thread, exec, exit).  The notification is
 *    inherited by new children/threads with their own file reference.
 *  - THREAD_STATE copies a consistent register snapshot of a Darling task.
 *    The target must be the caller or a stopped (SIGSTOP / ptrace-stop) task
 *    the caller may ptrace.  This builds on existing ptrace checks and ptrace
 *    stop state instead of duplicating ptrace.
 *
 * Per-task state lives in a small hash table keyed by task_struct pointer, and
 * lifecycle events come from the existing sched tracepoints.  This keeps the
 * change self-contained in this file (plus one kernel/Makefile line) and
 * avoids touching fork/exec/exit/sched core files.
 */
#include <linux/eventfd.h>
#include <linux/file.h>
#include <linux/fs.h>
#include <linux/hash.h>
#include <linux/hashtable.h>
#include <linux/init.h>
#include <linux/ioctl.h>
#include <linux/miscdevice.h>
#include <linux/pid.h>
#include <linux/ptrace.h>
#include <linux/sched.h>
#include <linux/sched/signal.h>
#include <linux/sched/task.h>
#include <linux/sched/task_stack.h>
#include <linux/slab.h>
#include <linux/spinlock.h>
#include <linux/uaccess.h>
#include <linux/workqueue.h>
#include <trace/events/sched.h>
#include <asm/ptrace.h>
#include <uapi/linux/emberken_darling.h>

#define EMBERKEN_DARLING_BUCKETS	64

struct emberken_darling_entry {
	struct hlist_node	node;
	struct task_struct	*task;		/* key: task pointer, valid while alive */
	u32			flags;
	u32			notify_mask;
	struct file		*notify_file;
	struct work_struct	cleanup;
};

static struct hlist_head emberken_darling_table[EMBERKEN_DARLING_BUCKETS];
static DEFINE_SPINLOCK(emberken_darling_lock);

static struct emberken_darling_entry *
emberken_darling_lookup_locked(struct task_struct *task)
{
	struct emberken_darling_entry *e;
	unsigned int bucket = hash_ptr(task, ilog2(EMBERKEN_DARLING_BUCKETS));

	hlist_for_each_entry(e, &emberken_darling_table[bucket], node) {
		if (e->task == task)
			return e;
	}
	return NULL;
}

static bool emberken_darling_read_flags(struct task_struct *task, u32 *out)
{
	struct emberken_darling_entry *e;
	unsigned long flags;
	bool found = false;

	spin_lock_irqsave(&emberken_darling_lock, flags);
	e = emberken_darling_lookup_locked(task);
	if (e) {
		*out = e->flags;
		found = true;
	}
	spin_unlock_irqrestore(&emberken_darling_lock, flags);
	return found;
}

static struct emberken_darling_entry *
emberken_darling_lookup(struct task_struct *task)
{
	struct emberken_darling_entry *e;
	unsigned long flags;

	spin_lock_irqsave(&emberken_darling_lock, flags);
	e = emberken_darling_lookup_locked(task);
	spin_unlock_irqrestore(&emberken_darling_lock, flags);
	return e;
}

static struct emberken_darling_entry *
emberken_darling_get_or_create(struct task_struct *task, gfp_t gfp)
{
	struct emberken_darling_entry *e;
	unsigned long flags;

	spin_lock_irqsave(&emberken_darling_lock, flags);
	e = emberken_darling_lookup_locked(task);
	spin_unlock_irqrestore(&emberken_darling_lock, flags);
	if (e)
		return e;

	e = kmalloc(sizeof(*e), gfp);
	if (!e)
		return NULL;
	memset(e, 0, sizeof(*e));
	e->task = task;

	spin_lock_irqsave(&emberken_darling_lock, flags);
	/* Recheck: another thread could have inserted it (should not happen). */
	if (emberken_darling_lookup_locked(task)) {
		spin_unlock_irqrestore(&emberken_darling_lock, flags);
		kfree(e);
		return NULL;
	}
	hlist_add_head(&e->node, &emberken_darling_table[
		hash_ptr(task, ilog2(EMBERKEN_DARLING_BUCKETS))]);
	spin_unlock_irqrestore(&emberken_darling_lock, flags);
	return e;
}

static void emberken_darling_signal_file(struct file *file, u32 mask, u32 event)
{
	struct eventfd_ctx *ctx;

	if (!file || !(mask & event))
		return;
	ctx = eventfd_ctx_fileget(file);
	if (!IS_ERR_OR_NULL(ctx)) {
		eventfd_signal(ctx);
		eventfd_ctx_put(ctx);
	}
}

static void emberken_darling_cleanup_work(struct work_struct *work)
{
	struct emberken_darling_entry *e =
		container_of(work, struct emberken_darling_entry, cleanup);
	struct file *file = e->notify_file;

	e->notify_file = NULL;
	if (file)
		fput(file);
	kfree(e);
}

/* Tracepoint callbacks never sleep: they use GFP_ATOMIC and defer fput. */

static void emberken_darling_fork_tp(void *ignore,
				     struct task_struct *parent,
				     struct task_struct *child)
{
	struct emberken_darling_entry *pe, *ce;
	struct file *child_file = NULL;
	u32 flags = 0, mask = 0, parent_flags = 0;
	bool have_parent = false;
	unsigned long irq_flags;

	spin_lock_irqsave(&emberken_darling_lock, irq_flags);
	pe = emberken_darling_lookup_locked(parent);
	if (pe) {
		have_parent = true;
		flags = pe->flags;
		mask = pe->notify_mask;
		parent_flags = pe->notify_mask;
		if (pe->notify_file)
			child_file = get_file(pe->notify_file);
	}
	spin_unlock_irqrestore(&emberken_darling_lock, irq_flags);

	if (!have_parent)
		return;

	/* Notify the parent (this runs in the parent's context). */
	emberken_darling_signal_file(child_file, parent_flags,
				     EMBERKEN_DARLING_EVENT_FORK);

	ce = kmalloc(sizeof(*ce), GFP_ATOMIC);
	if (!ce) {
		/* Parent still holds a ref; dropped here (never last ref). */
		if (child_file)
			fput(child_file);
		return;
	}
	memset(ce, 0, sizeof(*ce));
	ce->task = child;
	ce->flags = flags;
	ce->notify_mask = mask;
	ce->notify_file = child_file;

	spin_lock_irqsave(&emberken_darling_lock, irq_flags);
	hlist_add_head(&ce->node, &emberken_darling_table[
		hash_ptr(child, ilog2(EMBERKEN_DARLING_BUCKETS))]);
	spin_unlock_irqrestore(&emberken_darling_lock, irq_flags);
}

static void emberken_darling_exec_tp(void *ignore, struct task_struct *task,
				     pid_t old_pid,
				     struct linux_binprm *bprm)
{
	struct emberken_darling_entry *e;
	struct file *file = NULL;
	u32 mask = 0;
	unsigned long irq_flags;

	spin_lock_irqsave(&emberken_darling_lock, irq_flags);
	e = emberken_darling_lookup_locked(task);
	if (e && e->notify_file && (e->notify_mask & EMBERKEN_DARLING_EVENT_EXEC)) {
		file = get_file(e->notify_file);
		mask = e->notify_mask;
	}
	spin_unlock_irqrestore(&emberken_darling_lock, irq_flags);

	if (file) {
		emberken_darling_signal_file(file, mask,
					     EMBERKEN_DARLING_EVENT_EXEC);
		fput(file);
	}
}

static void emberken_darling_exit_tp(void *ignore, struct task_struct *task)
{
	struct emberken_darling_entry *e = NULL;
	unsigned long irq_flags;

	spin_lock_irqsave(&emberken_darling_lock, irq_flags);
	e = emberken_darling_lookup_locked(task);
	if (e) {
		hlist_del(&e->node);
	}
	spin_unlock_irqrestore(&emberken_darling_lock, irq_flags);

	if (!e)
		return;

	emberken_darling_signal_file(e->notify_file, e->notify_mask,
				     EMBERKEN_DARLING_EVENT_EXIT);
	INIT_WORK(&e->cleanup, emberken_darling_cleanup_work);
	schedule_work(&e->cleanup);
}

static long emberken_darling_query(unsigned long user_arg)
{
	u32 flags = 0;

	emberken_darling_read_flags(current, &flags);
	return put_user(flags, (u32 __user *)user_arg) ? -EFAULT : 0;
}

static long emberken_darling_claim(void)
{
	struct emberken_darling_entry *e =
		emberken_darling_get_or_create(current, GFP_KERNEL);
	unsigned long irq_flags;

	if (!e)
		return -ENOMEM;
	spin_lock_irqsave(&emberken_darling_lock, irq_flags);
	e->flags |= EMBERKEN_DARLING_FLAG_CLAIMED;
	spin_unlock_irqrestore(&emberken_darling_lock, irq_flags);
	return 0;
}

static long emberken_darling_release(void)
{
	struct emberken_darling_entry *e = emberken_darling_lookup(current);
	unsigned long irq_flags;

	if (!e)
		return 0;
	spin_lock_irqsave(&emberken_darling_lock, irq_flags);
	e->flags &= ~EMBERKEN_DARLING_FLAG_CLAIMED;
	spin_unlock_irqrestore(&emberken_darling_lock, irq_flags);
	return 0;
}

static long emberken_darling_notify(unsigned long user_arg)
{
	struct emberken_darling_notify req;
	struct emberken_darling_entry *e;
	struct file *new_file, *old_file = NULL;
	unsigned long irq_flags;

	if (copy_from_user(&req, (void __user *)user_arg, sizeof(req)))
		return -EFAULT;
	if (req.mask == 0 || (req.mask & ~EMBERKEN_DARLING_EVENT_ALL))
		return -EINVAL;

#ifdef CONFIG_EVENTFD
	new_file = eventfd_fget((int)req.fd);
	if (IS_ERR(new_file))
		return PTR_ERR(new_file);
#else
	return -ENOSYS;
#endif

	e = emberken_darling_get_or_create(current, GFP_KERNEL);
	if (!e) {
		fput(new_file);
		return -ENOMEM;
	}

	spin_lock_irqsave(&emberken_darling_lock, irq_flags);
	old_file = e->notify_file;
	e->notify_file = new_file;
	e->notify_mask = req.mask;
	spin_unlock_irqrestore(&emberken_darling_lock, irq_flags);

	if (old_file)
		fput(old_file);
	return 0;
}

static long emberken_darling_thread_state(unsigned long user_arg)
{
	struct emberken_darling_thread_state st;
	struct task_struct *task;
	struct pt_regs regs;
	struct sighand_struct *sighand;
	unsigned long irq_flags;
	u32 tid;
	u32 state_bits = 0;
	u32 flags = 0;
	long ret = 0;
	bool found;

	BUILD_BUG_ON(sizeof(struct pt_regs) > sizeof(st.regs));

	if (copy_from_user(&st, (void __user *)user_arg, sizeof(st)))
		return -EFAULT;
	if (st.size != sizeof(st))
		return -EINVAL;

	tid = st.tid;
	if (tid == 0 || tid == task_pid_vnr(current)) {
		task = current;
		get_task_struct(task);
	} else {
		task = find_get_task_by_vpid(tid);
		if (!task)
			return -ESRCH;
	}

	found = emberken_darling_read_flags(task, &flags);
	if (!found || !(flags & EMBERKEN_DARLING_FLAG_CLAIMED)) {
		ret = -EACCES;
		goto out_task;
	}

	if (task != current &&
	    !ptrace_may_access(task, PTRACE_MODE_ATTACH_REALCREDS)) {
		ret = -EPERM;
		goto out_task;
	}

	sighand = lock_task_sighand(task, &irq_flags);
	if (!sighand) {
		ret = -ESRCH;
		goto out_task;
	}

	if (task == current) {
		memcpy(&regs, task_pt_regs(task), sizeof(regs));
		state_bits = EMBERKEN_DARLING_STATE_RUNNING;
		state_bits |= task_is_stopped(task) ?
			EMBERKEN_DARLING_STATE_STOPPED :
			(task_is_traced(task) ? EMBERKEN_DARLING_STATE_TRACED : 0);
	} else {
		if (!task_is_stopped_or_traced(task)) {
			unlock_task_sighand(task, &irq_flags);
			ret = -EBUSY;
			goto out_task;
		}
		memcpy(&regs, task_pt_regs(task), sizeof(regs));
		if (task_is_traced(task))
			state_bits = EMBERKEN_DARLING_STATE_TRACED;
		else
			state_bits = EMBERKEN_DARLING_STATE_STOPPED;
	}

	unlock_task_sighand(task, &irq_flags);

	st.size = sizeof(st);
	st.tid = task_pid_vnr(task);
	st.state = state_bits;
	st.flags = flags;
	st.regs_size = sizeof(regs);
	st.reserved = 0;
	memset(st.regs, 0, sizeof(st.regs));
	memcpy(st.regs, &regs, sizeof(regs));

	if (copy_to_user((void __user *)user_arg, &st, sizeof(st)))
		ret = -EFAULT;

out_task:
	put_task_struct(task);
	return ret;
}

static long emberken_darling_ioctl(struct file *file, unsigned int cmd,
				   unsigned long arg)
{
	switch (cmd) {
	case EMBERKEN_DARLING_IOCTL_QUERY:
		if (!arg)
			return -EINVAL;
		return emberken_darling_query(arg);
	case EMBERKEN_DARLING_IOCTL_CLAIM:
		if (arg)
			return -EINVAL;
		return emberken_darling_claim();
	case EMBERKEN_DARLING_IOCTL_RELEASE:
		if (arg)
			return -EINVAL;
		return emberken_darling_release();
	case EMBERKEN_DARLING_IOCTL_NOTIFY:
		if (!arg)
			return -EINVAL;
		return emberken_darling_notify(arg);
	case EMBERKEN_DARLING_IOCTL_THREAD_STATE:
		if (!arg)
			return -EINVAL;
		return emberken_darling_thread_state(arg);
	default:
		return -ENOTTY;
	}
}

static const struct file_operations emberken_darling_fops = {
	.owner		= THIS_MODULE,
	.unlocked_ioctl	= emberken_darling_ioctl,
#ifdef CONFIG_COMPAT
	.compat_ioctl	= emberken_darling_ioctl,
#endif
	.llseek		= noop_llseek,
};

static struct miscdevice emberken_darling_misc = {
	.minor	= MISC_DYNAMIC_MINOR,
	.name	= "emberken_darling",
	.fops	= &emberken_darling_fops,
	.mode	= 0666,
};

static int __init emberken_darling_init(void)
{
	int ret;

	if (!IS_ENABLED(CONFIG_TRACEPOINTS))
		return -ENOSYS;

	ret = misc_register(&emberken_darling_misc);
	if (ret)
		return ret;
	ret = register_trace_sched_process_fork(
		emberken_darling_fork_tp, NULL);
	if (ret)
		goto err_misc;
	ret = register_trace_sched_process_exec(
		emberken_darling_exec_tp, NULL);
	if (ret)
		goto err_fork;
	ret = register_trace_sched_process_exit(
		emberken_darling_exit_tp, NULL);
	if (ret)
		goto err_exec;
	return 0;

err_exec:
	unregister_trace_sched_process_exec(emberken_darling_exec_tp, NULL);
err_fork:
	unregister_trace_sched_process_fork(emberken_darling_fork_tp, NULL);
err_misc:
	misc_deregister(&emberken_darling_misc);
	return ret;
}
device_initcall(emberken_darling_init);
