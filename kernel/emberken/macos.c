// SPDX-License-Identifier: GPL-2.0
/*
 * EmberKen macOS personality: syscall entry, Darwin BSD syscall numbers
 * and error-return convention (carry flag + Darwin errno).
 */

#include <linux/cred.h>
#include <linux/fcntl.h>
#include <linux/fdtable.h>
#include <linux/fs.h>
#include <linux/mm.h>
#include <linux/personality.h>
#include <linux/ptrace.h>
#include <linux/sched.h>
#include <linux/sched/signal.h>
#include <linux/syscalls.h>
#include <linux/uaccess.h>
#include <asm/processor-flags.h>

#include <linux/emberken_macos.h>
#include "macos.h"

/* Darwin errno values (XNU bsd/sys/errno.h). */
#define DARWIN_EPERM		1
#define DARWIN_ENOENT		2
#define DARWIN_EINTR		4
#define DARWIN_EIO		5
#define DARWIN_EBADF		9
#define DARWIN_EAGAIN		35
#define DARWIN_ENOMEM		12
#define DARWIN_EACCES		13
#define DARWIN_EFAULT		14
#define DARWIN_EBUSY		16
#define DARWIN_EEXIST		17
#define DARWIN_ENOTDIR		20
#define DARWIN_EISDIR		21
#define DARWIN_EINVAL		22
#define DARWIN_EMFILE		24
#define DARWIN_ENOTTY		25
#define DARWIN_EFBIG		27
#define DARWIN_ENOSPC		28
#define DARWIN_ESPIPE		29
#define DARWIN_EROFS		30
#define DARWIN_EPIPE		32
#define DARWIN_ENAMETOOLONG	63
#define DARWIN_ENOTEMPTY	66
#define DARWIN_ENOSYS		78
#define DARWIN_ENOTSUP		45
#define DARWIN_EOVERFLOW	84
#define DARWIN_ECANCELED	89

bool emberk_macos_active(void)
{
	return (current->personality & EMBERKEN_PERSONALITY_MASK) != 0;
}

int emberk_errno_to_darwin(int err)
{
	switch (err) {
	case EPERM:		return DARWIN_EPERM;
	case ENOENT:		return DARWIN_ENOENT;
	case EINTR:		return DARWIN_EINTR;
	case EIO:		return DARWIN_EIO;
	case EBADF:		return DARWIN_EBADF;
	case EAGAIN:		return DARWIN_EAGAIN;
	case ENOMEM:		return DARWIN_ENOMEM;
	case EACCES:		return DARWIN_EACCES;
	case EFAULT:		return DARWIN_EFAULT;
	case EBUSY:		return DARWIN_EBUSY;
	case EEXIST:		return DARWIN_EEXIST;
	case ENOTDIR:		return DARWIN_ENOTDIR;
	case EISDIR:		return DARWIN_EISDIR;
	case EINVAL:		return DARWIN_EINVAL;
	case EMFILE:		return DARWIN_EMFILE;
	case ENOTTY:		return DARWIN_ENOTTY;
	case EFBIG:		return DARWIN_EFBIG;
	case ENOSPC:		return DARWIN_ENOSPC;
	case ESPIPE:		return DARWIN_ESPIPE;
	case EROFS:		return DARWIN_EROFS;
	case EPIPE:		return DARWIN_EPIPE;
	case ENAMETOOLONG:	return DARWIN_ENAMETOOLONG;
	case ENOTEMPTY:		return DARWIN_ENOTEMPTY;
	case ENOSYS:		return DARWIN_ENOSYS;
	case EOPNOTSUPP:	return DARWIN_ENOTSUP;
	case EOVERFLOW:		return DARWIN_EOVERFLOW;
	case ECANCELED:		return DARWIN_ECANCELED;
	case EDQUOT:		return DARWIN_ENOSPC;
	default:		return DARWIN_EINVAL;
	}
}

/*
 * Darwin BSD syscalls report errors through the carry flag: CF clear
 * means RAX is the result, CF set means RAX is a positive Darwin errno.
 * Setting regs->flags forces the syscall return path to use IRET, which
 * restores the modified user flags.
 */
long emberk_bsd_return(struct pt_regs *regs, long ret)
{
	if (ret < 0) {
		int err = (int)-ret;

		regs->ax = emberk_errno_to_darwin(err);
		regs->flags |= X86_EFLAGS_CF;
		return regs->ax;
	}

	regs->flags &= ~X86_EFLAGS_CF;
	regs->ax = ret;
	return ret;
}

static int emberk_open_flags(int flags)
{
	int out = 0;

	switch (flags & 0x3) {
	case 0: out = O_RDONLY; break;
	case 1: out = O_WRONLY; break;
	case 2: out = O_RDWR; break;
	default: return -EINVAL;
	}
	if (flags & 0x00000004) out |= O_NONBLOCK;
	if (flags & 0x00000008) out |= O_APPEND;
	if (flags & 0x00000080) out |= O_SYNC;
	if (flags & 0x00000100) out |= O_NOFOLLOW;
	if (flags & 0x00000200) out |= O_CREAT;
	if (flags & 0x00000400) out |= O_TRUNC;
	if (flags & 0x00000800) out |= O_EXCL;
	if (flags & 0x00020000) out |= O_NOCTTY;
	if (flags & 0x00100000) out |= O_DIRECTORY;
	if (flags & 0x01000000) out |= O_CLOEXEC;
	return out;
}

static long emberk_bsd_dispatch(struct pt_regs *regs, int nr)
{
	unsigned long a0 = regs->di;
	unsigned long a1 = regs->si;
	unsigned long a2 = regs->dx;
	unsigned long a3 = regs->r10;
	long ret;

	switch (nr) {
	case EMBERK_BSD_SYS_EXIT:
		do_exit((a0 & 0xff) << 8);
		return 0;
	case EMBERK_BSD_SYS_NOSYS:
		return -ENOSYS;
	case EMBERK_BSD_SYS_READ:
		ret = ksys_read((unsigned int)a0, (char __user *)a1, (size_t)a2);
		break;
	case EMBERK_BSD_SYS_WRITE:
		ret = ksys_write((unsigned int)a0, (const char __user *)a1,
				 (size_t)a2);
		break;
	case EMBERK_BSD_SYS_OPEN: {
		int oflags = emberk_open_flags((int)a1);

		if (oflags < 0)
			return oflags;
		ret = do_sys_open(AT_FDCWD, (const char __user *)a0,
				  oflags, (umode_t)a2);
		break;
	}
	case EMBERK_BSD_SYS_CLOSE:
		ret = close_fd((unsigned int)a0);
		break;
	case EMBERK_BSD_SYS_GETPID:
		ret = task_tgid_vnr(current);
		break;
	case EMBERK_BSD_SYS_FORK:
		return -ENOSYS;
	case EMBERK_BSD_SYS_KQUEUE:
		ret = emberk_bsd_kqueue(regs);
		break;
	case EMBERK_BSD_SYS_KEVENT:
		ret = emberk_bsd_kevent(regs, false);
		break;
	case EMBERK_BSD_SYS_KEVENT64:
		ret = emberk_bsd_kevent(regs, true);
		break;
	default:
		(void)a3;
		return -ENOSYS;
	}
	return ret;
}

static long emberk_bsd_syscall(struct pt_regs *regs, int nr)
{
	long ret = emberk_bsd_dispatch(regs, nr);

	return emberk_bsd_return(regs, ret);
}

static long emberk_mach_dispatch(struct pt_regs *regs, int trap)
{
	switch (trap) {
	case EMBERK_MACH_TRAP_VM_ALLOCATE:
	case EMBERK_MACH_TRAP_VM_PURGABLE_CONTROL:
	case EMBERK_MACH_TRAP_VM_DEALLOCATE:
	case EMBERK_MACH_TRAP_VM_PROTECT:
	case EMBERK_MACH_TRAP_VM_MAP:
		return emberk_mach_vm_trap(regs, trap);
	default:
		return emberk_mach_trap(regs, trap);
	}
}

/*
 * Called from do_syscall_x64() before the Linux table lookup.  Returns
 * false for normal Linux processes, so Linux dispatch is unchanged.
 */
bool emberken_macos_syscall(struct pt_regs *regs, int nr)
{
	if (unlikely(!emberk_macos_active()))
		return false;

	if (nr < 0) {
		long r = emberk_mach_dispatch(regs, -nr);

		regs->ax = r;
	} else {
		emberk_bsd_syscall(regs, nr);
	}
	return true;
}
