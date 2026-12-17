// SPDX-License-Identifier: GPL-2.0
/*
 * EmberKen Mach IPC basics for the macOS personality.
 *
 * Implements Mach port names/rights, task/thread/host self ports and
 * mach_msg send/receive on a port queue.  Call numbers and error codes
 * follow XNU (osfmk/mach/syscall_sw.h, port.h, message.h, kern_return.h).
 *
 * Scope note: port namespaces are per task and messages stay inside
 * one task for now.  Cross-task port transfer, port sets, vouchers,
 * out-of-line descriptors and mach_msg2 are not implemented and return
 * real Mach error codes (KERN_NOT_SUPPORTED / MACH_SEND_INVALID_DEST).
 */

#include <linux/kernel.h>
#include <linux/list.h>
#include <linux/mutex.h>
#include <linux/ptrace.h>
#include <linux/sched.h>
#include <linux/slab.h>
#include <linux/spinlock.h>
#include <linux/uaccess.h>
#include <linux/wait.h>

#include <linux/emberken_macos.h>
#include "macos.h"

/* XNU kern_return_t values. */
#define KERN_SUCCESS			0
#define KERN_INVALID_ADDRESS		1
#define KERN_PROTECTION_FAILURE		2
#define KERN_NO_SPACE			3
#define KERN_INVALID_ARGUMENT		4
#define KERN_FAILURE			5
#define KERN_MEMORY_FAILURE		9
#define KERN_NAME_EXISTS		13
#define KERN_INVALID_NAME		15
#define KERN_INVALID_TASK		16
#define KERN_INVALID_RIGHT		17
#define KERN_INVALID_CAPABILITY		20
#define KERN_NOT_SUPPORTED		46

/* XNU MACH_SEND_/MACH_RCV_ error codes. */
#define MACH_MSG_SUCCESS		0x00000000
#define MACH_SEND_INVALID_DEST		0x10000003
#define MACH_SEND_TIMED_OUT		0x10000004
#define MACH_SEND_INTERRUPTED		0x10000007
#define MACH_SEND_MSG_TOO_SMALL		0x10000008
#define MACH_SEND_INVALID_MEMORY	0x1000000c
#define MACH_SEND_TOO_LARGE		0x1000000e
#define MACH_SEND_INVALID_HEADER	0x10000010
#define MACH_RCV_INVALID_NAME		0x10004002
#define MACH_RCV_TIMED_OUT		0x10004003
#define MACH_RCV_TOO_LARGE		0x10004004
#define MACH_RCV_INTERRUPTED		0x10004005
#define MACH_RCV_PORT_DIED		0x10004009
#define MACH_RCV_HEADER_ERROR		0x1000400b
#define MACH_RCV_INVALID_DATA		0x10004008

#define EMBERK_MACH_MSG_MAX		(1024 * 1024)
#define EMBERK_MACH_NAME_START		0x100

struct emberk_mach_obj {
	struct list_head link;
	spinlock_t qlock;
	struct list_head msgs;
	wait_queue_head_t wq;
	u32 refs;
	u32 recv_names;
};

struct emberk_mach_name {
	struct list_head link;
	struct emberk_mach_obj *obj;
	u32 name;
	u32 send_refs;
	u32 send_once_refs;
	bool recv;
};

struct emberk_mach_msg {
	struct list_head link;
	u32 size;
	u8 data[] __aligned(4);
};

struct emberk_mach_state {
	struct list_head link;
	struct task_struct *task;
	struct mutex lock;
	struct list_head names;
	struct list_head objs;
	u32 next_name;
	u32 task_port;
	u32 thread_port;
	u32 host_port;
};

static LIST_HEAD(emberk_mach_states);
static DEFINE_SPINLOCK(emberk_mach_states_lock);

static struct emberk_mach_state *mach_find_state_locked(struct task_struct *t)
{
	struct emberk_mach_state *st;

	list_for_each_entry(st, &emberk_mach_states, link) {
		if (st->task == t)
			return st;
	}
	return NULL;
}

struct emberk_mach_state *emberk_mach_state_get(void)
{
	struct emberk_mach_state *st;

	spin_lock(&emberk_mach_states_lock);
	st = mach_find_state_locked(current);
	if (!st) {
		st = kzalloc(sizeof(*st), GFP_ATOMIC);
		if (st) {
			st->task = current;
			st->next_name = EMBERK_MACH_NAME_START;
			mutex_init(&st->lock);
			INIT_LIST_HEAD(&st->names);
			INIT_LIST_HEAD(&st->objs);
			list_add_tail(&st->link, &emberk_mach_states);
		}
	}
	spin_unlock(&emberk_mach_states_lock);
	if (!st)
		return NULL;
	mutex_lock(&st->lock);
	return st;
}

void emberk_mach_state_put(struct emberk_mach_state *st)
{
	mutex_unlock(&st->lock);
}

static void mach_free_state(struct emberk_mach_state *st)
{
	struct emberk_mach_name *n, *ntmp;
	struct emberk_mach_obj *o, *otmp;
	struct emberk_mach_msg *m, *mtmp;

	list_for_each_entry_safe(n, ntmp, &st->names, link)
		kfree(n);
	list_for_each_entry_safe(o, otmp, &st->objs, link) {
		list_for_each_entry_safe(m, mtmp, &o->msgs, link)
			kfree(m);
		kfree(o);
	}
	kfree(st);
}

void emberken_macos_task_exit(struct task_struct *tsk)
{
	struct emberk_mach_state *st;

	spin_lock(&emberk_mach_states_lock);
	st = mach_find_state_locked(tsk);
	if (st)
		list_del(&st->link);
	spin_unlock(&emberk_mach_states_lock);
	if (st)
		mach_free_state(st);
}

static struct emberk_mach_name *mach_find_name(struct emberk_mach_state *st,
					       u32 name)
{
	struct emberk_mach_name *e;

	if (!name)
		return NULL;
	list_for_each_entry(e, &st->names, link) {
		if (e->name == name)
			return e;
	}
	return NULL;
}

static struct emberk_mach_obj *mach_new_obj(struct emberk_mach_state *st)
{
	struct emberk_mach_obj *o;

	o = kzalloc(sizeof(*o), GFP_KERNEL);
	if (!o)
		return NULL;
	spin_lock_init(&o->qlock);
	INIT_LIST_HEAD(&o->msgs);
	init_waitqueue_head(&o->wq);
	list_add_tail(&o->link, &st->objs);
	return o;
}

static u32 mach_next_name(struct emberk_mach_state *st)
{
	u32 n;

	for (;;) {
		n = st->next_name++;
		if (n == 0 || n == 0xffffffffu)
			continue;
		if (!mach_find_name(st, n))
			return n;
	}
}

static struct emberk_mach_name *mach_add_name(struct emberk_mach_state *st,
					      struct emberk_mach_obj *o,
					      bool recv, u32 send_refs,
					      u32 send_once_refs)
{
	struct emberk_mach_name *e;

	e = kzalloc(sizeof(*e), GFP_KERNEL);
	if (!e)
		return NULL;
	e->name = mach_next_name(st);
	e->obj = o;
	e->recv = recv;
	e->send_refs = send_refs;
	e->send_once_refs = send_once_refs;
	o->refs++;
	if (recv)
		o->recv_names++;
	list_add_tail(&e->link, &st->names);
	return e;
}

static void mach_free_obj_locked(struct emberk_mach_state *st,
				 struct emberk_mach_obj *o)
{
	struct emberk_mach_msg *m, *mtmp;

	list_del(&o->link);
	list_for_each_entry_safe(m, mtmp, &o->msgs, link)
		kfree(m);
	kfree(o);
}

static void mach_put_name_locked(struct emberk_mach_state *st,
				 struct emberk_mach_name *e)
{
	struct emberk_mach_obj *o = e->obj;
	bool recv = e->recv;

	list_del(&e->link);
	kfree(e);
	if (recv)
		o->recv_names--;
	o->refs--;
	if (!o->refs)
		mach_free_obj_locked(st, o);
}

static bool mach_name_dead(struct emberk_mach_name *e)
{
	return !e->recv && !e->send_refs && !e->send_once_refs;
}

bool emberk_mach_task_name_valid(struct emberk_mach_state *st, u32 task_name)
{
	return task_name && st->task_port && task_name == st->task_port;
}

u32 emberk_mach_task_port_locked(struct emberk_mach_state *st)
{
	struct emberk_mach_obj *o;
	struct emberk_mach_name *e;

	if (st->task_port)
		return st->task_port;
	o = mach_new_obj(st);
	if (!o)
		return 0;
	e = mach_add_name(st, o, true, 1, 0);
	if (!e)
		return 0;
	st->task_port = e->name;
	return st->task_port;
}

static u32 mach_self_port_locked(struct emberk_mach_state *st, u32 *slot)
{
	struct emberk_mach_obj *o;
	struct emberk_mach_name *e;

	if (*slot)
		return *slot;
	if (slot == &st->task_port)
		return emberk_mach_task_port_locked(st);
	o = mach_new_obj(st);
	if (!o)
		return 0;
	e = mach_add_name(st, o, true, 1, 0);
	if (!e)
		return 0;
	*slot = e->name;
	return *slot;
}

static long mach_port_allocate_one(struct emberk_mach_state *st, u32 right,
				   u32 *out)
{
	struct emberk_mach_obj *o;
	struct emberk_mach_name *e;

	switch (right) {
	case EMBERK_MACH_PORT_RIGHT_RECEIVE:
	case EMBERK_MACH_PORT_RIGHT_SEND:
	case EMBERK_MACH_PORT_RIGHT_SEND_ONCE:
		break;
	case EMBERK_MACH_PORT_RIGHT_PORT_SET:
		return KERN_NOT_SUPPORTED;
	default:
		return KERN_INVALID_ARGUMENT;
	}

	o = mach_new_obj(st);
	if (!o)
		return KERN_NO_SPACE;
	e = mach_add_name(st, o,
			  right == EMBERK_MACH_PORT_RIGHT_RECEIVE,
			  right == EMBERK_MACH_PORT_RIGHT_SEND ? 1 : 0,
			  right == EMBERK_MACH_PORT_RIGHT_SEND_ONCE ? 1 : 0);
	if (!e)
		return KERN_NO_SPACE;
	*out = e->name;
	return KERN_SUCCESS;
}

static long mach_port_allocate_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	u32 right = (u32)regs->si;
	void __user *outp = (void __user *)regs->dx;
	struct emberk_mach_state *st;
	u32 name = 0;
	long ret;

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!emberk_mach_task_name_valid(st, task_name)) {
		emberk_mach_state_put(st);
		return KERN_INVALID_ARGUMENT;
	}
	ret = mach_port_allocate_one(st, right, &name);
	emberk_mach_state_put(st);
	if (ret != KERN_SUCCESS)
		return ret;
	if (copy_to_user(outp, &name, sizeof(name)))
		return KERN_INVALID_ARGUMENT;
	return KERN_SUCCESS;
}

static long mach_port_deallocate_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	u32 name = (u32)regs->si;
	struct emberk_mach_state *st;
	struct emberk_mach_name *e;
	long ret = KERN_SUCCESS;

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!emberk_mach_task_name_valid(st, task_name)) {
		ret = KERN_INVALID_ARGUMENT;
		goto out;
	}
	e = mach_find_name(st, name);
	if (!e) {
		ret = KERN_INVALID_NAME;
		goto out;
	}
	if (e->send_refs) {
		e->send_refs--;
	} else if (e->send_once_refs) {
		e->send_once_refs--;
	} else {
		ret = KERN_INVALID_RIGHT;
		goto out;
	}
	if (mach_name_dead(e))
		mach_put_name_locked(st, e);
out:
	emberk_mach_state_put(st);
	return ret;
}

static long mach_port_mod_refs_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	u32 name = (u32)regs->si;
	u32 right = (u32)regs->dx;
	int delta = (int)regs->r10;
	struct emberk_mach_state *st;
	struct emberk_mach_name *e;
	u32 *refs;
	long ret = KERN_SUCCESS;

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!emberk_mach_task_name_valid(st, task_name)) {
		ret = KERN_INVALID_ARGUMENT;
		goto out;
	}
	e = mach_find_name(st, name);
	if (!e) {
		ret = KERN_INVALID_NAME;
		goto out;
	}
	if (right == EMBERK_MACH_PORT_RIGHT_SEND)
		refs = &e->send_refs;
	else if (right == EMBERK_MACH_PORT_RIGHT_SEND_ONCE)
		refs = &e->send_once_refs;
	else if (right == EMBERK_MACH_PORT_RIGHT_RECEIVE) {
		ret = KERN_NOT_SUPPORTED;
		goto out;
	} else {
		ret = KERN_INVALID_RIGHT;
		goto out;
	}
	if (delta < 0 && *refs < (u32)(-delta)) {
		ret = KERN_INVALID_RIGHT;
		goto out;
	}
	*refs += delta;
	if (delta > 0 && right == EMBERK_MACH_PORT_RIGHT_SEND &&
	    !e->recv && !e->obj->recv_names) {
		/* Still allowed: a port with no receive right is dead. */
	}
	if (mach_name_dead(e))
		mach_put_name_locked(st, e);
out:
	emberk_mach_state_put(st);
	return ret;
}

static long mach_port_insert_right_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	u32 name = (u32)regs->si;
	u32 poly_name = (u32)regs->dx;
	u32 disposition = (u32)regs->r10;
	struct emberk_mach_state *st;
	struct emberk_mach_name *poly, *target;
	struct emberk_mach_obj *o;
	long ret = KERN_SUCCESS;

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!emberk_mach_task_name_valid(st, task_name)) {
		ret = KERN_INVALID_ARGUMENT;
		goto out;
	}
	poly = mach_find_name(st, poly_name);
	if (!poly) {
		ret = KERN_INVALID_NAME;
		goto out;
	}
	o = poly->obj;

	switch (disposition) {
	case EMBERK_MACH_MSG_TYPE_MAKE_SEND:
		if (!poly->recv) {
			ret = KERN_INVALID_RIGHT;
			goto out;
		}
		break;
	case EMBERK_MACH_MSG_TYPE_COPY_SEND:
		if (!poly->send_refs) {
			ret = KERN_INVALID_RIGHT;
			goto out;
		}
		break;
	case EMBERK_MACH_MSG_TYPE_MAKE_SEND_ONCE:
		if (!poly->recv) {
			ret = KERN_INVALID_RIGHT;
			goto out;
		}
		break;
	case EMBERK_MACH_MSG_TYPE_MOVE_SEND:
		if (!poly->send_refs) {
			ret = KERN_INVALID_RIGHT;
			goto out;
		}
		break;
	default:
		ret = KERN_NOT_SUPPORTED;
		goto out;
	}

	if (!name) {
		target = mach_add_name(st, o, false,
				       disposition == EMBERK_MACH_MSG_TYPE_MAKE_SEND ||
				       disposition == EMBERK_MACH_MSG_TYPE_COPY_SEND ||
				       disposition == EMBERK_MACH_MSG_TYPE_MOVE_SEND ? 1 : 0,
				       disposition == EMBERK_MACH_MSG_TYPE_MAKE_SEND_ONCE ? 1 : 0);
		if (!target) {
			ret = KERN_NO_SPACE;
			goto out;
		}
	} else {
		target = mach_find_name(st, name);
		if (!target) {
			ret = KERN_INVALID_NAME;
			goto out;
		} else if (target->obj != o) {
			ret = KERN_NAME_EXISTS;
			goto out;
		} else {
			if (disposition == EMBERK_MACH_MSG_TYPE_MAKE_SEND ||
			    disposition == EMBERK_MACH_MSG_TYPE_COPY_SEND ||
			    disposition == EMBERK_MACH_MSG_TYPE_MOVE_SEND)
				target->send_refs++;
			else
				target->send_once_refs++;
		}
	}

	if (disposition == EMBERK_MACH_MSG_TYPE_MOVE_SEND) {
		poly->send_refs--;
		if (mach_name_dead(poly))
			mach_put_name_locked(st, poly);
	}
out:
	emberk_mach_state_put(st);
	return ret;
}

static long mach_msg_uarg(struct pt_regs *regs, int trap)
{
	void __user *msgp = (void __user *)regs->di;
	u32 option = (u32)regs->si;
	u32 send_size = (u32)regs->dx;
	u32 rcv_size = (u32)regs->r10;
	u32 rcv_name = (u32)regs->r8;
	u32 timeout_ms = (u32)regs->r9;
	struct emberk_mach_state *st;
	struct emberk_mach_name *e;
	struct emberk_mach_obj *obj = NULL;
	struct emberk_mach_msg *m;
	struct emberk_mach_msg_header hdr;
	long ret = MACH_MSG_SUCCESS;

	if (trap == EMBERK_MACH_TRAP_MSG_OVERWRITE)
		return KERN_NOT_SUPPORTED;
	if (!(option & (EMBERK_MACH_SEND_MSG | EMBERK_MACH_RCV_MSG)))
		return MACH_MSG_SUCCESS;
	st = emberk_mach_state_get();
	if (!st)
		return MACH_SEND_INVALID_MEMORY;

	if (option & EMBERK_MACH_SEND_MSG) {
		if (send_size < sizeof(hdr)) {
			ret = MACH_SEND_MSG_TOO_SMALL;
			goto out;
		}
		if (send_size > EMBERK_MACH_MSG_MAX) {
			ret = MACH_SEND_TOO_LARGE;
			goto out;
		}
		if (copy_from_user(&hdr, msgp, sizeof(hdr))) {
			ret = MACH_SEND_INVALID_MEMORY;
			goto out;
		}
		if (hdr.size < sizeof(hdr)) {
			ret = MACH_SEND_MSG_TOO_SMALL;
			goto out;
		}
		if (hdr.size > send_size || hdr.size > EMBERK_MACH_MSG_MAX) {
			ret = hdr.size > EMBERK_MACH_MSG_MAX ?
				MACH_SEND_TOO_LARGE : MACH_SEND_INVALID_HEADER;
			goto out;
		}
		e = mach_find_name(st, hdr.remote_port);
		if (!e || (!e->send_refs && !e->send_once_refs)) {
			ret = MACH_SEND_INVALID_DEST;
			goto out;
		}
		obj = e->obj;
		if (!obj->recv_names) {
			ret = MACH_SEND_INVALID_DEST;
			goto out;
		}
		m = kmalloc(sizeof(*m) + hdr.size, GFP_KERNEL);
		if (!m) {
			ret = MACH_SEND_INVALID_MEMORY;
			goto out;
		}
		m->size = hdr.size;
		if (copy_from_user(m->data, msgp, hdr.size)) {
			kfree(m);
			ret = MACH_SEND_INVALID_MEMORY;
			goto out;
		}
		if (e->send_once_refs) {
			e->send_once_refs--;
			if (mach_name_dead(e))
				mach_put_name_locked(st, e);
		}
		spin_lock(&obj->qlock);
		list_add_tail(&m->link, &obj->msgs);
		spin_unlock(&obj->qlock);
		wake_up_interruptible_all(&obj->wq);
	}

	if (option & EMBERK_MACH_RCV_MSG) {
		unsigned long deadline = 0;
		bool have_timeout = !!(option & EMBERK_MACH_RCV_TIMEOUT);
		DECLARE_WAITQUEUE(wait, current);

		if (have_timeout)
			deadline = jiffies + msecs_to_jiffies(timeout_ms);
		if (rcv_size < sizeof(struct emberk_mach_msg_header)) {
			ret = MACH_RCV_HEADER_ERROR;
			goto out;
		}
		e = mach_find_name(st, rcv_name);
		if (!e || !e->recv) {
			ret = MACH_RCV_INVALID_NAME;
			goto out;
		}
		obj = e->obj;
		if (!obj->recv_names) {
			ret = MACH_RCV_PORT_DIED;
			goto out;
		}

		for (;;) {
			m = NULL;
			spin_lock(&obj->qlock);
			if (!list_empty(&obj->msgs)) {
				m = list_first_entry(&obj->msgs,
						     struct emberk_mach_msg,
						     link);
				list_del(&m->link);
			}
			spin_unlock(&obj->qlock);
			if (m)
				break;
			if (have_timeout) {
				if (time_after_eq(jiffies, deadline)) {
					ret = MACH_RCV_TIMED_OUT;
					goto out;
				}
			}
			__set_current_state(TASK_INTERRUPTIBLE);
			add_wait_queue(&obj->wq, &wait);
			mutex_unlock(&st->lock);
			spin_lock(&obj->qlock);
			if (!list_empty(&obj->msgs)) {
				spin_unlock(&obj->qlock);
				schedule_timeout(0);
			} else {
				spin_unlock(&obj->qlock);
				if (have_timeout) {
					unsigned long left =
						deadline - jiffies;

					schedule_timeout(left ? left : 1);
				} else {
					schedule_timeout(MAX_SCHEDULE_TIMEOUT);
				}
			}
			__set_current_state(TASK_RUNNING);
			remove_wait_queue(&obj->wq, &wait);
			mutex_lock(&st->lock);
			if (signal_pending(current)) {
				ret = MACH_RCV_INTERRUPTED;
				goto out;
			}
			if (have_timeout && time_after_eq(jiffies, deadline)) {
				/* Re-check queue once more below on next loop? */
			}
		}

		if (m->size > rcv_size) {
			spin_lock(&obj->qlock);
			list_add(&m->link, &obj->msgs);
			spin_unlock(&obj->qlock);
			ret = MACH_RCV_TOO_LARGE;
			goto out;
		}
		{
			struct emberk_mach_msg_header *mh =
				(struct emberk_mach_msg_header *)m->data;

			mh->local_port = rcv_name;
			mh->remote_port = 0; /* reply-port transfer not ready */
		}
		mutex_unlock(&st->lock);
		if (copy_to_user(msgp, m->data, m->size)) {
			kfree(m);
			return MACH_RCV_INVALID_DATA;
		}
		kfree(m);
		return MACH_MSG_SUCCESS;
	}

out:
	emberk_mach_state_put(st);
	return ret;
}

static long mach_task_for_pid_trap(struct pt_regs *regs, bool name_for_pid)
{
	u32 target_tport = (u32)regs->di;
	int pid = (int)regs->si;
	void __user *outp = (void __user *)regs->dx;
	struct emberk_mach_state *st;
	u32 port;
	long ret = KERN_SUCCESS;

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!emberk_mach_task_name_valid(st, target_tport)) {
		ret = KERN_INVALID_ARGUMENT;
		goto out;
	}
	(void)name_for_pid;
	if (pid != task_tgid_vnr(current)) {
		ret = KERN_FAILURE;
		goto out;
	}
	port = emberk_mach_task_port_locked(st);
	if (!port) {
		ret = KERN_FAILURE;
		goto out;
	}
	emberk_mach_state_put(st);
	if (copy_to_user(outp, &port, sizeof(port)))
		return KERN_INVALID_ARGUMENT;
	return KERN_SUCCESS;
out:
	emberk_mach_state_put(st);
	return ret;
}

static long mach_pid_for_task_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	void __user *outp = (void __user *)regs->si;
	struct emberk_mach_state *st;
	int pid;
	long ret = KERN_SUCCESS;

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!emberk_mach_task_name_valid(st, task_name)) {
		ret = KERN_INVALID_TASK;
		goto out;
	}
	pid = task_tgid_vnr(current);
	emberk_mach_state_put(st);
	if (copy_to_user(outp, &pid, sizeof(pid)))
		return KERN_INVALID_ARGUMENT;
	return KERN_SUCCESS;
out:
	emberk_mach_state_put(st);
	return ret;
}

long emberk_mach_trap(struct pt_regs *regs, int trap)
{
	struct emberk_mach_state *st;
	u32 name;
	long ret;

	switch (trap) {
	case EMBERK_MACH_TRAP_PORT_ALLOCATE:
		return mach_port_allocate_trap(regs);
	case EMBERK_MACH_TRAP_PORT_DEALLOCATE:
		return mach_port_deallocate_trap(regs);
	case EMBERK_MACH_TRAP_PORT_MOD_REFS:
		return mach_port_mod_refs_trap(regs);
	case EMBERK_MACH_TRAP_PORT_INSERT_RIGHT:
		return mach_port_insert_right_trap(regs);
	case EMBERK_MACH_TRAP_MSG:
		return mach_msg_uarg(regs, trap);
	case EMBERK_MACH_TRAP_MSG_OVERWRITE:
	case EMBERK_MACH_TRAP_MSG2:
		return mach_msg_uarg(regs, trap);
	case EMBERK_MACH_TRAP_TASK_FOR_PID:
		return mach_task_for_pid_trap(regs, false);
	case EMBERK_MACH_TRAP_TASK_NAME_FOR_PID:
		return mach_task_for_pid_trap(regs, true);
	case EMBERK_MACH_TRAP_PID_FOR_TASK:
		return mach_pid_for_task_trap(regs);
	case EMBERK_MACH_TRAP_REPLY_PORT:
	case EMBERK_MACH_TRAP_SPECIAL_REPLY_PORT:
		st = emberk_mach_state_get();
		if (!st)
			return 0;
		name = 0;
		ret = mach_port_allocate_one(st,
					     EMBERK_MACH_PORT_RIGHT_RECEIVE,
					     &name);
		emberk_mach_state_put(st);
		return ret == KERN_SUCCESS ? (long)name : 0;
	case EMBERK_MACH_TRAP_TASK_SELF:
		st = emberk_mach_state_get();
		if (!st)
			return 0;
		name = emberk_mach_task_port_locked(st);
		emberk_mach_state_put(st);
		return (long)name;
	case EMBERK_MACH_TRAP_THREAD_SELF:
		st = emberk_mach_state_get();
		if (!st)
			return 0;
		name = mach_self_port_locked(st, &st->thread_port);
		emberk_mach_state_put(st);
		return (long)name;
	case EMBERK_MACH_TRAP_HOST_SELF:
		st = emberk_mach_state_get();
		if (!st)
			return 0;
		name = mach_self_port_locked(st, &st->host_port);
		emberk_mach_state_put(st);
		return (long)name;
	case EMBERK_MACH_TRAP_PORT_MOVE_MEMBER:
	case EMBERK_MACH_TRAP_PORT_CONSTRUCT:
	case EMBERK_MACH_TRAP_PORT_DESTRUCT:
	case EMBERK_MACH_TRAP_SEMAPHORE_SIGNAL:
	case EMBERK_MACH_TRAP_SEMAPHORE_WAIT:
		return KERN_NOT_SUPPORTED;
	default:
		/* XNU kern_invalid() returns KERN_INVALID_ARGUMENT. */
		return KERN_INVALID_ARGUMENT;
	}
}
