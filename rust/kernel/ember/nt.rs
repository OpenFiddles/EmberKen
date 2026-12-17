// SPDX-License-Identifier: GPL-2.0
//! Windows/NT x64 syscall table for tasks in the NT personality.
//!
//! ABI (x86-64, NT calling convention):
//! * service number in `RAX` (low 32 bits),
//! * arguments 1-4 in `R10`, `RDX`, `R8`, `R9` (the `syscall` instruction
//!   clobbers `RCX`, so ntdll stubs move `RCX` to `R10` first),
//! * arguments 5-9 at `[RSP+0x28]`, `[RSP+0x30]`, ... on the user stack,
//! * return value is an `NTSTATUS` in `RAX` (we zero-extend the 32-bit value).
//!
//! Service numbers are the published Windows 10/11 x64 numbers
//! (j00ru/windows-syscalls `x64/csv/nt.csv`).
//!
//! Implemented:
//! * `NtWriteFile` (0x08) - console stdout/stderr handles only,
//! * `NtAllocateVirtualMemory` (0x18) - anonymous private memory,
//! * `NtFreeVirtualMemory` (0x1E) - `MEM_DECOMMIT`/`MEM_RELEASE` with a size,
//! * `NtTerminateProcess` (0x2C) - current process (`HANDLE -1`) only.
//!
//! Every other service number returns `STATUS_NOT_IMPLEMENTED`, never a
//! fake success. Unsupported features of the implemented calls (async I/O,
//! byte offsets, `ZeroBits`, region tracking) return an honest error too.
//!
//! Initial console handles: `0x4` = stdin, `0x8` = stdout, `0xC` = stderr
//! (the same style as Windows console standard handles). `NtWriteFile` on
//! `0x8`/`0xC` writes to the task's Linux fd 1/2 through `kernel_write()`,
//! i.e. the real console/tty path.

use crate::bindings;
use crate::ffi::{c_long, c_uint, c_ulong, c_void};

// NTSTATUS values (MS-ERREF / ntstatus.h).
const STATUS_SUCCESS: u32 = 0x0000_0000;
const STATUS_UNSUCCESSFUL: u32 = 0xC000_0001;
const STATUS_NOT_IMPLEMENTED: u32 = 0xC000_0002;
const STATUS_ACCESS_VIOLATION: u32 = 0xC000_0005;
const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
const STATUS_NO_MEMORY: u32 = 0xC000_0017;
const STATUS_CONFLICTING_ADDRESSES: u32 = 0xC000_0018;
const STATUS_INVALID_SYSTEM_SERVICE: u32 = 0xC000_001C;

// x64 NT service numbers (Windows 10/11).
const SYS_NT_WRITE_FILE: u32 = 0x08;
const SYS_NT_ALLOCATE_VIRTUAL_MEMORY: u32 = 0x18;
const SYS_NT_FREE_VIRTUAL_MEMORY: u32 = 0x1E;
const SYS_NT_TERMINATE_PROCESS: u32 = 0x2C;

// First service number past the valid NT range.
const NT_MAX_SERVICE: u32 = 0x1000;

// Console handles given to every NT-personality task.
const HANDLE_STD_INPUT: u64 = 0x4;
const HANDLE_STD_OUTPUT: u64 = 0x8;
const HANDLE_STD_ERROR: u64 = 0xC;
const HANDLE_CURRENT_PROCESS: u64 = u64::MAX; // (HANDLE)-1

// Linux errno values we translate.
const EPERM: i32 = 1;
const EBADF: i32 = 9;
const ENOMEM: i32 = 12;
const EFAULT: i32 = 14;
const EEXIST: i32 = 17;
const EINVAL: i32 = 22;

// Linux mm constants (x86-64 asm-generic).
const PROT_NONE: c_ulong = 0x0;
const PROT_READ: c_ulong = 0x1;
const PROT_WRITE: c_ulong = 0x2;
const PROT_EXEC: c_ulong = 0x4;
const MAP_PRIVATE: c_ulong = 0x02;
const MAP_ANONYMOUS: c_ulong = 0x20;
const MAP_FIXED_NOREPLACE: c_ulong = 0x100000;

const PAGE_SIZE: u64 = 4096;
const ALLOC_GRANULARITY: u64 = 65536;

// Windows memory protection and allocation constants.
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_WRITECOPY: u32 = 0x08;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const PAGE_GUARD: u32 = 0x100;
const PAGE_NOCACHE: u32 = 0x200;
const PAGE_WRITECOMBINE: u32 = 0x400;
const PAGE_PROTECT_MASK: u32 = 0xFF;

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_COMMIT_MASK: u32 = 0x3000;
const MEM_DECOMMIT: u32 = 0x4000;
const MEM_RELEASE: u32 = 0x8000;
const MEM_FREE_MASK: u32 = 0x8000;

/// Entry point called by the x86-64 syscall path for NT-personality tasks.
///
/// Returns the NTSTATUS value to place in `RAX`.
#[no_mangle]
pub(super) extern "C" fn ember_nt_syscall(regs: *const bindings::pt_regs, nr: c_uint) -> c_long {
    if regs.is_null() {
        return STATUS_INVALID_PARAMETER as c_long;
    }

    let status = match nr {
        SYS_NT_WRITE_FILE => nt_write_file(regs),
        SYS_NT_ALLOCATE_VIRTUAL_MEMORY => nt_allocate_virtual_memory(regs),
        SYS_NT_FREE_VIRTUAL_MEMORY => nt_free_virtual_memory(regs),
        SYS_NT_TERMINATE_PROCESS => nt_terminate_process(regs),
        _ => {
            if nr < NT_MAX_SERVICE {
                STATUS_NOT_IMPLEMENTED
            } else {
                STATUS_INVALID_SYSTEM_SERVICE
            }
        }
    };

    status as c_long
}

/// Access to NT syscall arguments in a `pt_regs`.
struct NtCall {
    regs: *const bindings::pt_regs,
}

impl NtCall {
    /// Read argument `n` (1-based). Arguments 5+ live on the user stack at
    /// `[RSP+0x28]`, `[RSP+0x30]`, ...
    fn arg(&self, n: usize) -> Result<u64, u32> {
        // SAFETY: `regs` is the valid pointer passed to `ember_nt_syscall`.
        let regs = unsafe { &*self.regs };
        Ok(match n {
            1 => regs.r10 as u64,
            2 => regs.dx as u64,
            3 => regs.r8 as u64,
            4 => regs.r9 as u64,
            _ => {
                let offset = 0x28u64 + ((n - 5) as u64) * 8;
                let sp = regs.sp as u64;
                let addr = sp.checked_add(offset).ok_or(STATUS_ACCESS_VIOLATION)?;
                read_user_u64(addr)?
            }
        })
    }
}

fn read_user_u64(user_ptr: u64) -> Result<u64, u32> {
    if user_ptr == 0 {
        return Err(STATUS_ACCESS_VIOLATION);
    }
    let mut value: u64 = 0;
    // SAFETY: `_copy_from_user` validates the user range and returns the
    // number of bytes it could not copy; `value` is a valid kernel buffer.
    let left = unsafe {
        bindings::_copy_from_user(
            &mut value as *mut u64 as *mut c_void,
            user_ptr as usize as *const c_void,
            core::mem::size_of::<u64>() as c_ulong,
        )
    };
    if left != 0 {
        Err(STATUS_ACCESS_VIOLATION)
    } else {
        Ok(value)
    }
}

fn write_user_u64(user_ptr: u64, value: u64) -> Result<(), u32> {
    if user_ptr == 0 {
        return Err(STATUS_ACCESS_VIOLATION);
    }
    // SAFETY: `_copy_to_user` validates the user destination and returns the
    // number of bytes it could not copy; `value` is a valid kernel source.
    let left = unsafe {
        bindings::_copy_to_user(
            user_ptr as usize as *mut c_void,
            &value as *const u64 as *const c_void,
            core::mem::size_of::<u64>() as c_ulong,
        )
    };
    if left != 0 {
        Err(STATUS_ACCESS_VIOLATION)
    } else {
        Ok(())
    }
}

fn status_from_errno(errno: i32) -> u32 {
    match errno {
        EBADF => STATUS_INVALID_HANDLE,
        ENOMEM => STATUS_NO_MEMORY,
        EFAULT => STATUS_ACCESS_VIOLATION,
        EEXIST => STATUS_CONFLICTING_ADDRESSES,
        EINVAL => STATUS_INVALID_PARAMETER,
        EPERM => STATUS_ACCESS_VIOLATION,
        _ => STATUS_UNSUCCESSFUL,
    }
}

/// Write `Status` and `Information` to an `IO_STATUS_BLOCK` in user memory.
fn write_io_status(io_status_ptr: u64, status: u32, information: u64) -> Result<(), u32> {
    // IO_STATUS_BLOCK is { union { NTSTATUS Status; PVOID Pointer; }; ULONG_PTR Information; }
    // Both fields are pointer-sized on x64.
    write_user_u64(io_status_ptr, status as u64)?;
    write_user_u64(io_status_ptr.wrapping_add(8), information)?;
    Ok(())
}

fn write_console_fd(fd: u32, buffer: u64, length: usize) -> (u32, usize) {
    if length == 0 {
        return (STATUS_SUCCESS, 0);
    }
    if buffer == 0 {
        return (STATUS_ACCESS_VIOLATION, 0);
    }

    // SAFETY: `fget()` returns a referenced `struct file *` or NULL.
    let file = unsafe { bindings::fget(fd) };
    if file.is_null() {
        return (STATUS_INVALID_HANDLE, 0);
    }

    let mut written: usize = 0;
    let mut chunk = [0u8; 256];
    let mut status = STATUS_SUCCESS;
    let mut pos: bindings::loff_t = 0;

    while written < length {
        let n = core::cmp::min(chunk.len(), length - written);
        let user_src = match buffer.checked_add(written as u64) {
            Some(addr) => addr,
            None => {
                status = STATUS_ACCESS_VIOLATION;
                break;
            }
        };

        // SAFETY: `_copy_from_user` validates the user range; `chunk` is a
        // valid kernel buffer of at least `n` bytes.
        let left = unsafe {
            bindings::_copy_from_user(
                chunk.as_mut_ptr() as *mut c_void,
                user_src as usize as *const c_void,
                n as c_ulong,
            )
        };
        if left != 0 {
            status = STATUS_ACCESS_VIOLATION;
            break;
        }

        // SAFETY: `file` is a live referenced file from `fget()` and `chunk`
        // is valid for `n` bytes. `kernel_write` goes through the tty/console
        // write path for the task's fd 1/2.
        let ret = unsafe {
            bindings::kernel_write(file, chunk.as_ptr() as *const c_void, n, &mut pos)
        };
        if ret < 0 {
            status = status_from_errno((-ret) as i32);
            break;
        }
        if ret == 0 {
            status = STATUS_UNSUCCESSFUL;
            break;
        }
        written += ret as usize;
        if (ret as usize) < n {
            break;
        }
    }

    // SAFETY: matching `fget()` reference.
    unsafe { bindings::fput(file) };

    (status, written)
}

/// `NtWriteFile(FileHandle, Event, ApcRoutine, ApcContext, IoStatusBlock,
/// Buffer, Length, ByteOffset, Key)`
fn nt_write_file(regs: *const bindings::pt_regs) -> u32 {
    let call = NtCall { regs };

    let handle = match call.arg(1) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let event = match call.arg(2) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let apc_routine = match call.arg(3) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let apc_context = match call.arg(4) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let io_status_ptr = match call.arg(5) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let buffer = match call.arg(6) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let length = match call.arg(7) {
        Ok(v) => v as u32,
        Err(s) => return s,
    };
    let byte_offset = match call.arg(8) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let key = match call.arg(9) {
        Ok(v) => v,
        Err(s) => return s,
    };

    // Async I/O, user APC delivery and byte offsets are not wired up yet.
    if event != 0 || apc_routine != 0 || apc_context != 0 || byte_offset != 0 || key != 0 {
        return STATUS_NOT_IMPLEMENTED;
    }
    if io_status_ptr == 0 {
        return STATUS_ACCESS_VIOLATION;
    }

    let fd = match handle {
        HANDLE_STD_OUTPUT => 1u32,
        HANDLE_STD_ERROR => 2u32,
        HANDLE_STD_INPUT => return STATUS_INVALID_HANDLE,
        _ => return STATUS_INVALID_HANDLE,
    };

    let (status, written) = write_console_fd(fd, buffer, length as usize);
    if let Err(s) = write_io_status(io_status_ptr, status, written as u64) {
        return s;
    }
    status
}

/// `NtTerminateProcess(HANDLE ProcessHandle, NTSTATUS ExitStatus)`
fn nt_terminate_process(regs: *const bindings::pt_regs) -> u32 {
    let call = NtCall { regs };
    let handle = match call.arg(1) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let exit_status = match call.arg(2) {
        Ok(v) => v,
        Err(s) => return s,
    };

    // Only the current process pseudo-handle is supported for now.
    if handle != HANDLE_CURRENT_PROCESS {
        return STATUS_INVALID_HANDLE;
    }

    // Same as Linux sys_exit(): the Linux wait status stores the exit code in
    // bits 8-15, so pass `exit_code << 8`. (Passing the raw value would make
    // the parent see a signal instead of an exit code.)
    let code = ((exit_status as u32) & 0xff) << 8;
    // SAFETY: `do_exit()` never returns; we are in this task's syscall context.
    unsafe { bindings::do_exit(code as c_long) }
}

fn prot_to_linux(protect: u32) -> Result<c_ulong, u32> {
    if protect & !(PAGE_PROTECT_MASK | PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE) != 0 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    if protect & (PAGE_GUARD | PAGE_WRITECOMBINE) != 0 {
        return Err(STATUS_NOT_IMPLEMENTED);
    }
    let base = match protect & PAGE_PROTECT_MASK {
        PAGE_NOACCESS => PROT_NONE,
        PAGE_READONLY => PROT_READ,
        PAGE_READWRITE | PAGE_WRITECOPY => PROT_READ | PROT_WRITE,
        PAGE_EXECUTE => PROT_EXEC,
        PAGE_EXECUTE_READ => PROT_READ | PROT_EXEC,
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => PROT_READ | PROT_WRITE | PROT_EXEC,
        _ => return Err(STATUS_INVALID_PARAMETER),
    };
    Ok(base)
}

fn round_up(value: u64, align: u64) -> Option<u64> {
    value.checked_add(align - 1).map(|v| v & !(align - 1))
}

/// `NtAllocateVirtualMemory(ProcessHandle, BaseAddress, ZeroBits, RegionSize,
/// AllocationType, Protect)`
fn nt_allocate_virtual_memory(regs: *const bindings::pt_regs) -> u32 {
    let call = NtCall { regs };
    let process = match call.arg(1) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let base_ptr = match call.arg(2) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let zero_bits = match call.arg(3) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let size_ptr = match call.arg(4) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let alloc_type = match call.arg(5) {
        Ok(v) => v as u32,
        Err(s) => return s,
    };
    let protect = match call.arg(6) {
        Ok(v) => v as u32,
        Err(s) => return s,
    };

    if process != HANDLE_CURRENT_PROCESS {
        return STATUS_INVALID_HANDLE;
    }
    if zero_bits != 0 {
        return STATUS_NOT_IMPLEMENTED;
    }
    if alloc_type & !MEM_COMMIT_MASK != 0 {
        return STATUS_NOT_IMPLEMENTED;
    }
    let wanted_type = alloc_type & MEM_COMMIT_MASK;
    if wanted_type != MEM_COMMIT && wanted_type != MEM_RESERVE && wanted_type != MEM_COMMIT_MASK {
        return STATUS_INVALID_PARAMETER;
    }

    let prot = match prot_to_linux(protect) {
        Ok(p) => p,
        Err(s) => return s,
    };

    let base_wanted = match read_user_u64(base_ptr) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let size_requested = match read_user_u64(size_ptr) {
        Ok(v) => v,
        Err(s) => return s,
    };
    if size_requested == 0 {
        return STATUS_INVALID_PARAMETER;
    }

    let size_rounded = match round_up(size_requested, PAGE_SIZE) {
        Some(v) => v,
        None => return STATUS_INVALID_PARAMETER,
    };
    let map_len = match round_up(size_rounded, ALLOC_GRANULARITY) {
        Some(v) => v,
        None => return STATUS_INVALID_PARAMETER,
    };

    let (addr, flags) = if base_wanted == 0 {
        (0u64, MAP_PRIVATE | MAP_ANONYMOUS)
    } else {
        // Windows rounds a requested base down to 64 KiB allocation granularity.
        let base = base_wanted & !(ALLOC_GRANULARITY - 1);
        if base == 0 {
            return STATUS_INVALID_PARAMETER;
        }
        (
            base,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
        )
    };

    // SAFETY: anonymous private mapping in the current task's mm; `vm_mmap`
    // validates the flags and range and returns an ERR_PTR on failure.
    let ret = unsafe {
        bindings::vm_mmap(
            core::ptr::null_mut(),
            addr as c_ulong,
            map_len as c_ulong,
            prot,
            flags,
            0,
        )
    };
    let ret_signed = ret as c_long;
    if ret_signed < 0 && ret_signed >= -4095 {
        return status_from_errno((-ret_signed) as i32);
    }
    if base_wanted != 0 && ret as u64 != addr {
        // SAFETY: we just mapped this range and nothing else uses it yet.
        unsafe { bindings::vm_munmap(ret, map_len as usize) };
        return STATUS_CONFLICTING_ADDRESSES;
    }

    if let Err(s) = write_user_u64(base_ptr, ret as u64) {
        // SAFETY: undo the mapping we just created.
        unsafe { bindings::vm_munmap(ret, map_len as usize) };
        return s;
    }
    if let Err(s) = write_user_u64(size_ptr, map_len) {
        unsafe { bindings::vm_munmap(ret, map_len as usize) };
        return s;
    }

    STATUS_SUCCESS
}

/// `NtFreeVirtualMemory(ProcessHandle, BaseAddress, RegionSize, FreeType)`
fn nt_free_virtual_memory(regs: *const bindings::pt_regs) -> u32 {
    let call = NtCall { regs };
    let process = match call.arg(1) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let base_ptr = match call.arg(2) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let size_ptr = match call.arg(3) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let free_type = match call.arg(4) {
        Ok(v) => v as u32,
        Err(s) => return s,
    };

    if process != HANDLE_CURRENT_PROCESS {
        return STATUS_INVALID_HANDLE;
    }
    let kind = free_type & MEM_FREE_MASK;
    if kind != MEM_DECOMMIT && kind != MEM_RELEASE {
        return STATUS_INVALID_PARAMETER;
    }
    if free_type & !(MEM_FREE_MASK | MEM_DECOMMIT) != 0 {
        return STATUS_NOT_IMPLEMENTED;
    }

    let base = match read_user_u64(base_ptr) {
        Ok(v) => v,
        Err(s) => return s,
    };
    let size = match read_user_u64(size_ptr) {
        Ok(v) => v,
        Err(s) => return s,
    };
    if base == 0 || base & (PAGE_SIZE - 1) != 0 {
        return STATUS_INVALID_PARAMETER;
    }
    if size == 0 {
        // Windows MEM_RELEASE takes a zero size and expects the kernel to
        // remember the reserved region; we do not track regions yet.
        return STATUS_NOT_IMPLEMENTED;
    }
    let size_rounded = match round_up(size, PAGE_SIZE) {
        Some(v) => v,
        None => return STATUS_INVALID_PARAMETER,
    };

    // SAFETY: unmapping a range in the current task's mm; errors are -errno.
    let ret = unsafe { bindings::vm_munmap(base as c_ulong, size_rounded as usize) };
    if ret < 0 {
        return status_from_errno(-ret);
    }

    if kind == MEM_RELEASE {
        if let Err(s) = write_user_u64(base_ptr, 0) {
            return s;
        }
        if let Err(s) = write_user_u64(size_ptr, 0) {
            return s;
        }
    }

    STATUS_SUCCESS
}
