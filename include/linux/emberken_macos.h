/* SPDX-License-Identifier: GPL-2.0 */
#ifndef _LINUX_EMBERKEN_MACOS_H
#define _LINUX_EMBERKEN_MACOS_H

#include <linux/types.h>

struct pt_regs;
struct task_struct;

/*
 * EmberKen macOS personality.
 *
 * The flag lives in task_struct::personality above the legacy low byte
 * (PER_MASK), so the Linux base personality stays PER_LINUX and all
 * existing personality() checks keep working.  It is off by default.
 * A process opts in with:
 *
 *	personality(0x10000000)		(Linux syscall 135)
 *
 * while this personality is active, positive syscall numbers use the
 * Darwin BSD table (bsd/kern/syscalls.master) and negative numbers use
 * the XNU Mach trap table (osfmk/mach/syscall_sw.h).
 */
#define EMBERKEN_PERSONALITY_MACOS	0x10000000U
#define EMBERKEN_PERSONALITY_MASK	0x10000000U

#ifdef CONFIG_X86_64
bool emberken_macos_syscall(struct pt_regs *regs, int nr);
void emberken_macos_task_exit(struct task_struct *tsk);
bool emberken_macos_active(void);
#else
static inline bool emberken_macos_syscall(struct pt_regs *regs, int nr)
{
	return false;
}

static inline void emberken_macos_task_exit(struct task_struct *tsk) { }

static inline bool emberken_macos_active(void)
{
	return false;
}
#endif

#endif /* _LINUX_EMBERKEN_MACOS_H */
