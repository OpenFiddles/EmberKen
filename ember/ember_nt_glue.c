// SPDX-License-Identifier: GPL-2.0
/*
 * Minimal C glue for the EmberKen Windows NT layer in ember/ember_nt.rs.
 * The kernel Rust bindings do not expose tracepoint registration or kprobes,
 * so these two mechanisms live here:
 *  - the sched_process_exit tracepoint schedules a work item that calls into
 *    Rust (the tracepoint runs in atomic context; object cleanup may sleep);
 *  - a kprobe on force_sig_fault() lets Rust print a clean Windows exception
 *    report for NT personality tasks, while Linux still delivers SIGSEGV.
 */
#include <linux/kernel.h>
#include <linux/kprobes.h>
#include <linux/sched.h>
#include <linux/sched/task.h>
#include <linux/slab.h>
#include <linux/workqueue.h>
#include <linux/ember_personality.h>
#include <trace/events/sched.h>

extern void ember_nt_on_task_exit(int tgid, int tid);
extern void ember_nt_fault_report(int sig, int code, unsigned long addr);

struct ember_exit_work {
	struct work_struct work;
	int tgid;
	int tid;
};

static void ember_exit_work_fn(struct work_struct *work)
{
	struct ember_exit_work *ew =
		container_of(work, struct ember_exit_work, work);

	ember_nt_on_task_exit(ew->tgid, ew->tid);
	kfree(ew);
}

static void ember_sched_process_exit(void *ignore, struct task_struct *task)
{
	struct ember_exit_work *ew;

	if (!ember_task_is_nt(task))
		return;
	ew = kmalloc(sizeof(*ew), GFP_ATOMIC);
	if (!ew)
		return;
	ew->tgid = task->tgid;
	ew->tid = task->pid;
	INIT_WORK(&ew->work, ember_exit_work_fn);
	schedule_work(&ew->work);
}

static int ember_fault_pre(struct kprobe *p, struct pt_regs *regs)
{
	ember_nt_fault_report((int)regs->di, (int)regs->si,
			      (unsigned long)regs->dx);
	return 0;
}

static struct kprobe ember_fault_kp = {
	.symbol_name = "force_sig_fault",
	.pre_handler = ember_fault_pre,
};

int ember_nt_glue_init(void)
{
	int ret;

	ret = register_trace_sched_process_exit(ember_sched_process_exit, NULL);
	if (ret) {
		pr_err("ember-nt: cannot register exit tracepoint: %d\n", ret);
		return ret;
	}
	ret = register_kprobe(&ember_fault_kp);
	if (ret)
		pr_warn("ember-nt: cannot register fault kprobe: %d\n", ret);
	return 0;
}
