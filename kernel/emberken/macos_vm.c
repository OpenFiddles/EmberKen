// SPDX-License-Identifier: GPL-2.0
/*
 * EmberKen Mach VM traps (vm_allocate / vm_deallocate / vm_map) on top
 * of the Linux mmap/munmap machinery.  Addresses and sizes follow XNU
 * mach_vm_* 64-bit types and page granularity.
 */

#include <linux/kernel.h>
#include <linux/mman.h>
#include <linux/mm.h>
#include <linux/ptrace.h>
#include <linux/sched.h>
#include <linux/slab.h>
#include <linux/uaccess.h>

#include <linux/emberken_macos.h>
#include "macos.h"

#define KERN_SUCCESS			0
#define KERN_INVALID_ADDRESS		1
#define KERN_PROTECTION_FAILURE		2
#define KERN_NO_SPACE			3
#define KERN_INVALID_ARGUMENT		4
#define KERN_NOT_SUPPORTED		46

#define EMBERK_VM_MAX_SIZE		(1UL << 30)

static long emberk_mm_error(int err)
{
	switch (err) {
	case -ENOMEM:
		return KERN_NO_SPACE;
	case -EEXIST:
		return KERN_NO_SPACE;
	case -EACCES:
	case -EPERM:
		return KERN_PROTECTION_FAILURE;
	case -EINVAL:
		return KERN_INVALID_ARGUMENT;
	default:
		return KERN_INVALID_ARGUMENT;
	}
}

static bool valid_task(struct emberk_mach_state *st, u32 task_name)
{
	return emberk_mach_task_name_valid(st, task_name);
}

static long vm_allocate_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	void __user *addrp = (void __user *)regs->si;
	u64 size = (u64)regs->dx;
	u32 flags = (u32)regs->r10;
	struct emberk_mach_state *st;
	u64 addr = 0;
	unsigned long map_flags = MAP_PRIVATE | MAP_ANONYMOUS;
	unsigned long res;
	long ret = KERN_SUCCESS;

	if (!size || size > EMBERK_VM_MAX_SIZE)
		return KERN_INVALID_ARGUMENT;
	if (flags & ~(EMBERK_VM_FLAGS_ANYWHERE | EMBERK_VM_FLAGS_OVERWRITE))
		return KERN_INVALID_ARGUMENT;
	if (overflows_type(size + PAGE_SIZE - 1, u64))
		return KERN_INVALID_ARGUMENT;
	size = PAGE_ALIGN(size);

	if (copy_from_user(&addr, addrp, sizeof(addr)))
		return KERN_INVALID_ADDRESS;
	if (flags & EMBERK_VM_FLAGS_ANYWHERE) {
		addr = 0;
	} else {
		if (addr & ~PAGE_MASK)
			return KERN_INVALID_ARGUMENT;
		if (flags & EMBERK_VM_FLAGS_OVERWRITE)
			map_flags |= MAP_FIXED;
		else
			map_flags |= MAP_FIXED_NOREPLACE;
	}

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!valid_task(st, task_name)) {
		emberk_mach_state_put(st);
		return KERN_INVALID_ARGUMENT;
	}
	emberk_mach_state_put(st);

	res = vm_mmap(NULL, addr, size, PROT_READ | PROT_WRITE, map_flags, 0);
	if (IS_ERR_VALUE(res))
		return emberk_mm_error((int)res);
	addr = res;
	if (copy_to_user(addrp, &addr, sizeof(addr))) {
		vm_munmap(addr, size);
		return KERN_INVALID_ARGUMENT;
	}
	return ret;
}

static long vm_deallocate_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	u64 addr = (u64)regs->si;
	u64 size = (u64)regs->dx;
	struct emberk_mach_state *st;
	int res;

	if (!size || size > EMBERK_VM_MAX_SIZE || (addr & ~PAGE_MASK))
		return KERN_INVALID_ADDRESS;
	if (overflows_type(size + PAGE_SIZE - 1, u64))
		return KERN_INVALID_ARGUMENT;
	size = PAGE_ALIGN(size);

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!valid_task(st, task_name)) {
		emberk_mach_state_put(st);
		return KERN_INVALID_ARGUMENT;
	}
	emberk_mach_state_put(st);

	res = vm_munmap(addr, size);
	if (res)
		return KERN_INVALID_ADDRESS;
	return KERN_SUCCESS;
}

static long vm_map_trap(struct pt_regs *regs)
{
	u32 task_name = (u32)regs->di;
	void __user *addrp = (void __user *)regs->si;
	u64 size = (u64)regs->dx;
	u64 mask = (u64)regs->r10;
	u32 flags = (u32)regs->r8;
	u32 prot = (u32)regs->r9;
	struct emberk_mach_state *st;
	u64 addr = 0;
	unsigned long map_flags = MAP_PRIVATE | MAP_ANONYMOUS;
	unsigned long lprot = 0;
	unsigned long res;

	if (!size || size > EMBERK_VM_MAX_SIZE)
		return KERN_INVALID_ARGUMENT;
	if (mask & ~(u64)(PAGE_SIZE - 1))
		return KERN_NOT_SUPPORTED;
	if (flags & ~(EMBERK_VM_FLAGS_ANYWHERE | EMBERK_VM_FLAGS_OVERWRITE))
		return KERN_INVALID_ARGUMENT;
	if (prot & ~(EMBERK_VM_PROT_READ | EMBERK_VM_PROT_WRITE |
		    EMBERK_VM_PROT_EXECUTE))
		return KERN_INVALID_ARGUMENT;
	if (prot & EMBERK_VM_PROT_READ)
		lprot |= PROT_READ;
	if (prot & EMBERK_VM_PROT_WRITE)
		lprot |= PROT_WRITE;
	if (prot & EMBERK_VM_PROT_EXECUTE)
		lprot |= PROT_EXEC;
	if (!lprot)
		lprot = PROT_NONE;
	if (overflows_type(size + PAGE_SIZE - 1, u64))
		return KERN_INVALID_ARGUMENT;
	size = PAGE_ALIGN(size);

	if (copy_from_user(&addr, addrp, sizeof(addr)))
		return KERN_INVALID_ADDRESS;
	if (flags & EMBERK_VM_FLAGS_ANYWHERE) {
		addr = 0;
	} else {
		if (addr & ~PAGE_MASK)
			return KERN_INVALID_ARGUMENT;
		if (flags & EMBERK_VM_FLAGS_OVERWRITE)
			map_flags |= MAP_FIXED;
		else
			map_flags |= MAP_FIXED_NOREPLACE;
	}

	st = emberk_mach_state_get();
	if (!st)
		return KERN_NO_SPACE;
	if (!valid_task(st, task_name)) {
		emberk_mach_state_put(st);
		return KERN_INVALID_ARGUMENT;
	}
	emberk_mach_state_put(st);

	res = vm_mmap(NULL, addr, size, lprot, map_flags, 0);
	if (IS_ERR_VALUE(res))
		return emberk_mm_error((int)res);
	addr = res;
	if (copy_to_user(addrp, &addr, sizeof(addr))) {
		vm_munmap(addr, size);
		return KERN_INVALID_ARGUMENT;
	}
	return KERN_SUCCESS;
}

long emberk_mach_vm_trap(struct pt_regs *regs, int trap)
{
	switch (trap) {
	case EMBERK_MACH_TRAP_VM_ALLOCATE:
		return vm_allocate_trap(regs);
	case EMBERK_MACH_TRAP_VM_DEALLOCATE:
		return vm_deallocate_trap(regs);
	case EMBERK_MACH_TRAP_VM_MAP:
		return vm_map_trap(regs);
	case EMBERK_MACH_TRAP_VM_PROTECT:
	case EMBERK_MACH_TRAP_VM_PURGABLE_CONTROL:
		return KERN_NOT_SUPPORTED;
	default:
		return KERN_INVALID_ARGUMENT;
	}
}
