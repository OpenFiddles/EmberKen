// SPDX-License-Identifier: GPL-2.0
/*
 * EmberKen syscall personality selection syscall (issue #1 part 1).
 *
 * x86-64 syscall 463:
 *   long ember_syscall_personality(unsigned int personality);
 *
 * Minimal C glue only: the syscall table needs a SYSCALL_DEFINE symbol.
 * Validation and the personality state change live in Rust
 * (rust/kernel/ember/mod.rs).
 */
#include <linux/syscalls.h>
#include <linux/ember_personality.h>

SYSCALL_DEFINE1(ember_syscall_personality, unsigned long, personality)
{
	return ember_set_syscall_personality(current, personality);
}
