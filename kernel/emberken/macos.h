/* SPDX-License-Identifier: GPL-2.0 */
#ifndef _KERNEL_EMBERKEN_MACOS_H
#define _KERNEL_EMBERKEN_MACOS_H

#include <linux/fs.h>
#include <linux/list.h>
#include <linux/mutex.h>
#include <linux/sched.h>
#include <linux/types.h>
#include <linux/wait.h>
#include <linux/ktime.h>

struct pt_regs;

/* Darwin BSD syscall numbers (XNU bsd/kern/syscalls.master). */
#define EMBERK_BSD_SYS_NOSYS		0
#define EMBERK_BSD_SYS_EXIT		1
#define EMBERK_BSD_SYS_FORK		2
#define EMBERK_BSD_SYS_READ		3
#define EMBERK_BSD_SYS_WRITE		4
#define EMBERK_BSD_SYS_OPEN		5
#define EMBERK_BSD_SYS_CLOSE		6
#define EMBERK_BSD_SYS_GETPID		20
#define EMBERK_BSD_SYS_PIPE		42
#define EMBERK_BSD_SYS_KQUEUE		362
#define EMBERK_BSD_SYS_KEVENT		363
#define EMBERK_BSD_SYS_KEVENT64		369

/* XNU Mach trap numbers (positive form; invoked as -number). */
#define EMBERK_MACH_TRAP_VM_ALLOCATE		10
#define EMBERK_MACH_TRAP_VM_PURGABLE_CONTROL	11
#define EMBERK_MACH_TRAP_VM_DEALLOCATE		12
#define EMBERK_MACH_TRAP_VM_PROTECT		14
#define EMBERK_MACH_TRAP_VM_MAP			15
#define EMBERK_MACH_TRAP_PORT_ALLOCATE		16
#define EMBERK_MACH_TRAP_PORT_DEALLOCATE	18
#define EMBERK_MACH_TRAP_PORT_MOD_REFS		19
#define EMBERK_MACH_TRAP_PORT_MOVE_MEMBER	20
#define EMBERK_MACH_TRAP_PORT_INSERT_RIGHT	21
#define EMBERK_MACH_TRAP_PORT_CONSTRUCT		24
#define EMBERK_MACH_TRAP_PORT_DESTRUCT		25
#define EMBERK_MACH_TRAP_REPLY_PORT		26
#define EMBERK_MACH_TRAP_THREAD_SELF		27
#define EMBERK_MACH_TRAP_TASK_SELF		28
#define EMBERK_MACH_TRAP_HOST_SELF		29
#define EMBERK_MACH_TRAP_MSG			31
#define EMBERK_MACH_TRAP_MSG_OVERWRITE		32
#define EMBERK_MACH_TRAP_SEMAPHORE_SIGNAL	33
#define EMBERK_MACH_TRAP_SEMAPHORE_WAIT		36
#define EMBERK_MACH_TRAP_TASK_NAME_FOR_PID	44
#define EMBERK_MACH_TRAP_TASK_FOR_PID		45
#define EMBERK_MACH_TRAP_PID_FOR_TASK		46
#define EMBERK_MACH_TRAP_MSG2			47
#define EMBERK_MACH_TRAP_SPECIAL_REPLY_PORT	50

/* Mach rights and message constants (XNU port.h / message.h). */
#define EMBERK_MACH_PORT_RIGHT_SEND		0
#define EMBERK_MACH_PORT_RIGHT_RECEIVE		1
#define EMBERK_MACH_PORT_RIGHT_SEND_ONCE	2
#define EMBERK_MACH_PORT_RIGHT_PORT_SET		3
#define EMBERK_MACH_PORT_RIGHT_DEAD_NAME	4

#define EMBERK_MACH_MSG_TYPE_NONE		0
#define EMBERK_MACH_MSG_TYPE_MOVE_RECEIVE	16
#define EMBERK_MACH_MSG_TYPE_MOVE_SEND		17
#define EMBERK_MACH_MSG_TYPE_MOVE_SEND_ONCE	18
#define EMBERK_MACH_MSG_TYPE_COPY_SEND		19
#define EMBERK_MACH_MSG_TYPE_MAKE_SEND		20
#define EMBERK_MACH_MSG_TYPE_MAKE_SEND_ONCE	21

#define EMBERK_MACH_SEND_MSG			0x00000001
#define EMBERK_MACH_RCV_MSG			0x00000002
#define EMBERK_MACH_SEND_TIMEOUT		0x00000010
#define EMBERK_MACH_SEND_INTERRUPT		0x00000040
#define EMBERK_MACH_SEND_NOTIFY			0x00000080
#define EMBERK_MACH_RCV_TIMEOUT			0x00000100
#define EMBERK_MACH_RCV_INTERRUPT		0x00000400
#define EMBERK_MACH_RCV_LARGE			0x00000004

/* Mach virtual memory constants (XNU mach/vm_map.h, vm_prot.h). */
#define EMBERK_VM_FLAGS_FIXED			0x00000000
#define EMBERK_VM_FLAGS_ANYWHERE		0x00000001
#define EMBERK_VM_FLAGS_OVERWRITE		0x00004000
#define EMBERK_VM_PROT_NONE			0x00
#define EMBERK_VM_PROT_READ			0x01
#define EMBERK_VM_PROT_WRITE			0x02
#define EMBERK_VM_PROT_EXECUTE			0x04

/* kqueue constants (XNU bsd/sys/event.h). */
#define EMBERK_EVFILT_READ		(-1)
#define EMBERK_EVFILT_WRITE		(-2)
#define EMBERK_EVFILT_VNODE		(-4)
#define EMBERK_EVFILT_PROC		(-5)
#define EMBERK_EVFILT_SIGNAL		(-6)
#define EMBERK_EVFILT_TIMER		(-7)
#define EMBERK_EVFILT_MACHPORT		(-8)
#define EMBERK_EVFILT_USER		(-10)

#define EMBERK_EV_ADD			0x0001
#define EMBERK_EV_DELETE			0x0002
#define EMBERK_EV_ENABLE			0x0004
#define EMBERK_EV_DISABLE			0x0008
#define EMBERK_EV_ONESHOT			0x0010
#define EMBERK_EV_CLEAR			0x0020
#define EMBERK_EV_RECEIPT			0x0040
#define EMBERK_EV_DISPATCH			0x0080
#define EMBERK_EV_EOF			0x8000
#define EMBERK_EV_ERROR			0x4000

#define EMBERK_NOTE_SECONDS		0x00000001
#define EMBERK_NOTE_USECONDS		0x00000002
#define EMBERK_NOTE_NSECONDS		0x00000004
#define EMBERK_NOTE_ABSOLUTE		0x00000008
#define EMBERK_NOTE_TRIGGER		0x01000000
#define EMBERK_NOTE_FFCTRLMASK		0xc0000000
#define EMBERK_NOTE_FFLAGSMASK		0x00ffffff
#define EMBERK_NOTE_FFNOP		0x00000000
#define EMBERK_NOTE_FFAND		0x40000000
#define EMBERK_NOTE_FFOR		0x80000000
#define EMBERK_NOTE_FFCOPY		0xc0000000

/* XNU structures used on the user/kernel boundary. */
struct emberk_mach_msg_header {
	u32 bits;
	u32 size;
	u32 remote_port;
	u32 local_port;
	u32 voucher_port;
	s32 id;
};

struct emberk_kevent {
	u64 ident;
	s16 filter;
	u16 flags;
	u32 fflags;
	s64 data;
	u64 udata;
};

struct emberk_kevent64 {
	u64 ident;
	s16 filter;
	u16 flags;
	u32 fflags;
	s64 data;
	u64 udata;
	u64 ext[2];
};

/* Per-task Mach IPC state. */
struct emberk_mach_name;
struct emberk_mach_state;

/* macos.c */
long emberk_bsd_return(struct pt_regs *regs, long ret);
int emberk_errno_to_darwin(int err);
bool emberk_macos_active(void);

/* macos_ipc.c */
long emberk_mach_trap(struct pt_regs *regs, int trap);
struct emberk_mach_state *emberk_mach_state_get(void);
void emberk_mach_state_put(struct emberk_mach_state *st);
bool emberk_mach_task_name_valid(struct emberk_mach_state *st, u32 task_name);
u32 emberk_mach_task_port_locked(struct emberk_mach_state *st);

/* macos_vm.c */
long emberk_mach_vm_trap(struct pt_regs *regs, int trap);

/* macos_kqueue.c */
long emberk_bsd_kqueue(struct pt_regs *regs);
long emberk_bsd_kevent(struct pt_regs *regs, bool is64);

#endif /* _KERNEL_EMBERKEN_MACOS_H */
