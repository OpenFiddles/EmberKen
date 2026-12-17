/* SPDX-License-Identifier: GPL-2.0 WITH Linux-syscall-note */
#ifndef _UAPI_LINUX_EMBER_PERSONALITY_H
#define _UAPI_LINUX_EMBER_PERSONALITY_H

/*
 * EmberKen syscall personalities.
 *
 * A task's syscall personality selects which syscall table the x86-64
 * syscall entry path uses. The default is native Linux; normal Linux
 * processes never need to touch this.
 *
 * Select one on x86-64 with syscall number 463:
 *   syscall(463, EMBER_PERSONALITY_NT);
 * Returns 0 on success, -EINVAL on a bad value, -ENOSYS if the kernel is
 * built without CONFIG_RUST. See docs/syscall-personality.md.
 */
#define EMBER_PERSONALITY_LINUX		0	/* native Linux syscall table (default) */
#define EMBER_PERSONALITY_NT		1	/* Windows/NT x64 syscall table */

#define EMBER_SYSCALL_PERSONALITY	463	/* x86-64 syscall number */

#endif /* _UAPI_LINUX_EMBER_PERSONALITY_H */
