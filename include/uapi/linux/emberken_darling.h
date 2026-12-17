/* SPDX-License-Identifier: GPL-2.0 WITH Linux-syscall-note */
/*
 * EmberKen kernel hooks for the Darling (macOS compatibility) layer.
 *
 * The interface is the ioctl(2) set on /dev/emberken_darling.  It is off by
 * default: a normal Linux process never opens the device and never sees any
 * personality change or notification.  A Darling loader (mldr /
 * darlingserver) opens the device and claims the personality explicitly.
 */
#ifndef _UAPI_LINUX_EMBERKEN_DARLING_H
#define _UAPI_LINUX_EMBERKEN_DARLING_H

#include <linux/ioctl.h>
#include <linux/types.h>

#define EMBERKEN_DARLING_DEVICE		"/dev/emberken_darling"
#define EMBERKEN_DARLING_IOC_MAGIC	0xEC

/* Flags returned by QUERY / stored in emberken_darling_thread_state.flags. */
#define EMBERKEN_DARLING_FLAG_CLAIMED		(1U << 0)

/* Process lifecycle events for NOTIFY (mask bit field). */
#define EMBERKEN_DARLING_EVENT_FORK		(1U << 0) /* new child/thread */
#define EMBERKEN_DARLING_EVENT_EXEC		(1U << 1)
#define EMBERKEN_DARLING_EVENT_EXIT		(1U << 2)
#define EMBERKEN_DARLING_EVENT_ALL		(EMBERKEN_DARLING_EVENT_FORK | \
						 EMBERKEN_DARLING_EVENT_EXEC | \
						 EMBERKEN_DARLING_EVENT_EXIT)

/* Thread state bits returned by THREAD_STATE. */
#define EMBERKEN_DARLING_STATE_RUNNING		(1U << 0)
#define EMBERKEN_DARLING_STATE_STOPPED		(1U << 1)
#define EMBERKEN_DARLING_STATE_TRACED		(1U << 2)

/* Maximum room for one architecture's struct pt_regs snapshot. */
#define EMBERKEN_DARLING_REGS_MAX		64

struct emberken_darling_notify {
	__u32	fd;	/* eventfd file descriptor to signal */
	__u32	mask;	/* EMBERKEN_DARLING_EVENT_* */
};

/*
 * THREAD_STATE argument.  The caller sets size = sizeof(this structure) and
 * tid (0 means the calling thread).  The kernel fills the rest.
 *
 * regs contains sizeof(struct pt_regs) bytes for the running architecture
 * (matching the arch's pt_regs layout); regs_size gives the byte count
 * actually copied.  The kernel clears the unused tail of regs.
 */
struct emberken_darling_thread_state {
	__u32	size;		/* in: sizeof(this structure) */
	__u32	tid;		/* in: target thread id, 0 = current */
	__u32	state;		/* out: EMBERKEN_DARLING_STATE_* */
	__u32	flags;		/* out: EMBERKEN_DARLING_FLAG_* */
	__u32	regs_size;	/* out: bytes copied into regs[] */
	__u32	reserved;	/* out: zero */
	__u64	regs[EMBERKEN_DARLING_REGS_MAX];	/* out: register snapshot */
};

/* Return the calling task's flags in *arg (a __u32). */
#define EMBERKEN_DARLING_IOCTL_QUERY \
	_IOR(EMBERKEN_DARLING_IOC_MAGIC, 0x00, __u32)
/* Mark the calling task as a Darling task (arg must be 0). */
#define EMBERKEN_DARLING_IOCTL_CLAIM \
	_IO(EMBERKEN_DARLING_IOC_MAGIC, 0x01)
/* Clear the calling task's Darling claim (arg must be 0). */
#define EMBERKEN_DARLING_IOCTL_RELEASE \
	_IO(EMBERKEN_DARLING_IOC_MAGIC, 0x02)
/* Register/replace an eventfd for process lifecycle notifications. */
#define EMBERKEN_DARLING_IOCTL_NOTIFY \
	_IOW(EMBERKEN_DARLING_IOC_MAGIC, 0x03, struct emberken_darling_notify)
/* Checkpoint/thread-state snapshot of a Darling task. */
#define EMBERKEN_DARLING_IOCTL_THREAD_STATE \
	_IOWR(EMBERKEN_DARLING_IOC_MAGIC, 0x04, struct emberken_darling_thread_state)

#endif /* _UAPI_LINUX_EMBERKEN_DARLING_H */
