/* SPDX-License-Identifier: GPL-2.0 */
#ifndef _LINUX_EMBER_PERSONALITY_H
#define _LINUX_EMBER_PERSONALITY_H

#include <linux/sched.h>
#include <linux/types.h>
#include <uapi/linux/ember_personality.h>

struct pt_regs;

/*
 * EmberKen syscall personality layer.
 *
 * The implementation lives in Rust (rust/kernel/ember/). This header is
 * only the C interface used by the syscall entry path and the tiny C
 * syscall glue. Everything is compiled out when CONFIG_RUST is disabled,
 * leaving normal Linux behavior untouched.
 *
 * The NT personality is stored as one spare high bit in the existing
 * task_struct::personality field (upstream uses bits 0-27 for Linux
 * personality flags), so no task_struct layout change is needed.
 * Bit 28 is used by the macOS personality in emberken_macos.h.
 */
#define EMBER_PERSONALITY_NT_BIT	0x20000000u

#ifdef CONFIG_RUST

static inline bool ember_task_is_nt(const struct task_struct *task)
{
	return (READ_ONCE(task->personality) & EMBER_PERSONALITY_NT_BIT) != 0;
}

long ember_nt_syscall(const struct pt_regs *regs, unsigned int nr);
long ember_set_syscall_personality(struct task_struct *task,
				   unsigned long personality);

#else /* !CONFIG_RUST */

static inline bool ember_task_is_nt(const struct task_struct *task)
{
	return false;
}

static inline long ember_nt_syscall(const struct pt_regs *regs,
				    unsigned int nr)
{
	return -ENOSYS;
}

static inline long ember_set_syscall_personality(struct task_struct *task,
						 unsigned long personality)
{
	return -ENOSYS;
}

#endif /* CONFIG_RUST */

#endif /* _LINUX_EMBER_PERSONALITY_H */
