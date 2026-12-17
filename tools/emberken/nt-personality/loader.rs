// SPDX-License-Identifier: GPL-2.0
//! Minimal Linux user-space loader for the EmberKen NT personality test.
//!
//! It is a static, no_std x86-64 Linux ELF that:
//!   1. reads a PE32+ executable with plain Linux syscalls,
//!   2. maps it at its preferred ImageBase (no imports, no relocations),
//!   3. calls syscall(463 /* EMBER_SYSCALL_PERSONALITY */, 1 /* NT */)
//!      as its last Linux syscall,
//!   4. jumps to the PE entry point. From then on every `syscall` is handled
//!      by the kernel's NT syscall table.
//!
//! Build (host):
//!   rustc --edition=2021 -O -C panic=abort -C relocation-model=static \
//!     -C link-arg=-nostdlib -C link-arg=-static -C link-arg=-no-pie \
//!     loader.rs -o nt-loader
//!
//! Usage: nt-loader /hello.exe

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

const SYS_READ: usize = 0;
const SYS_WRITE: usize = 1;
const SYS_MMAP: usize = 9;
const SYS_EMBER_SYSCALL_PERSONALITY: usize = 463;
const SYS_EXIT_GROUP: usize = 231;
const SYS_OPENAT: usize = 257;

const AT_FDCWD: usize = usize::MAX - 99; // -100
const O_RDONLY: usize = 0;

const PROT_READ: usize = 1;
const PROT_WRITE: usize = 2;
const PROT_EXEC: usize = 4;
const MAP_PRIVATE: usize = 0x02;
const MAP_ANONYMOUS: usize = 0x20;
const MAP_FIXED_NOREPLACE: usize = 0x100000;

const EMBER_PERSONALITY_NT: usize = 1;

const FILE_BUF_SIZE: usize = 64 * 1024;
static mut FILE_BUF: [u8; FILE_BUF_SIZE] = [0; FILE_BUF_SIZE];

global_asm!(
    ".globl _start",
    "_start:",
    "    mov rdi, rsp",
    "    and rsp, -16",
    "    call nt_main",
    "    ud2",
);

#[inline(always)]
unsafe fn syscall6(
    nr: usize,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
    a6: usize,
) -> isize {
    let ret: isize;
    asm!(
        "syscall",
        inlateout("rax") nr => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        in("r10") a4,
        in("r8") a5,
        in("r9") a6,
        lateout("rcx") _,
        lateout("r11") _,
    );
    ret
}

fn write_stderr(msg: &[u8]) {
    unsafe {
        syscall6(SYS_WRITE, 2, msg.as_ptr() as usize, msg.len(), 0, 0, 0);
    }
}

fn fail(msg: &[u8]) -> ! {
    write_stderr(b"nt-loader: ");
    write_stderr(msg);
    write_stderr(b"\n");
    unsafe {
        syscall6(SYS_EXIT_GROUP, 1, 0, 0, 0, 0, 0);
    }
    loop {}
}

#[allow(dead_code)]
fn exit(code: usize) -> ! {
    unsafe {
        syscall6(SYS_EXIT_GROUP, code, 0, 0, 0, 0, 0);
    }
    loop {}
}

fn rd_u16(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}
fn rd_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}
fn rd_u64(buf: &[u8], off: usize) -> u64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&buf[off..off + 8]);
    u64::from_le_bytes(b)
}

/// Read argv[1] from the initial stack pointer passed by `_start`.
unsafe fn arg_path(sp: *const usize) -> Option<&'static str> {
    let argc = *sp;
    if argc < 2 {
        return None;
    }
    // sp[0] = argc, sp[1] = argv[0], sp[2] = argv[1].
    let ptr = *sp.add(2) as *const u8;
    let mut len = 0usize;
    while *ptr.add(len) != 0 && len < 4096 {
        len += 1;
    }
    let bytes = core::slice::from_raw_parts(ptr, len);
    core::str::from_utf8(bytes).ok()
}

#[no_mangle]
pub extern "C" fn nt_main(sp: *const usize) -> ! {
    let path = unsafe { arg_path(sp) }.unwrap_or("/hello.exe");
    let bytes = path.as_bytes();

    let mut path_buf = [0u8; 256];
    if bytes.len() >= path_buf.len() {
        fail(b"path too long");
    }
    path_buf[..bytes.len()].copy_from_slice(bytes);

    let fd = unsafe {
        syscall6(
            SYS_OPENAT,
            AT_FDCWD,
            path_buf.as_ptr() as usize,
            O_RDONLY,
            0,
            0,
            0,
        )
    };
    if fd < 0 {
        fail(b"cannot open PE file");
    }

    // SAFETY: single-threaded loader owns FILE_BUF.
    let buf = unsafe { &mut *(core::ptr::addr_of_mut!(FILE_BUF) as *mut [u8; FILE_BUF_SIZE]) };
    let mut len = 0usize;
    loop {
        if len == FILE_BUF_SIZE {
            fail(b"PE file too large");
        }
        let n = unsafe {
            syscall6(
                SYS_READ,
                fd as usize,
                buf.as_mut_ptr().add(len) as usize,
                FILE_BUF_SIZE - len,
                0,
                0,
                0,
            )
        };
        if n < 0 {
            fail(b"read failed");
        }
        if n == 0 {
            break;
        }
        len += n as usize;
    }
    let file: &[u8] = &buf[..len];

    if len < 0x200 || &file[0..2] != b"MZ" {
        fail(b"not a PE file (no MZ)");
    }
    let e_lfanew = rd_u32(file, 0x3c) as usize;
    if e_lfanew + 0x18 > len || &file[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        fail(b"not a PE file (no PE signature)");
    }
    let coff = e_lfanew + 4;
    if rd_u16(file, coff) != 0x8664 {
        fail(b"not an x86-64 PE (machine != 0x8664)");
    }
    let num_sections = rd_u16(file, coff + 2) as usize;
    let opt_size = rd_u16(file, coff + 16) as usize;
    let opt = coff + 20;
    if opt + opt_size > len || opt_size < 0xf0 {
        fail(b"bad optional header");
    }
    if rd_u16(file, opt) != 0x20b {
        fail(b"not PE32+ (magic != 0x20b)");
    }

    let entry_rva = rd_u32(file, opt + 0x10) as u64;
    let image_base = rd_u64(file, opt + 0x18);
    let size_of_image = rd_u32(file, opt + 0x38) as u64;
    let size_of_headers = rd_u32(file, opt + 0x3c) as usize;
    let num_dirs = rd_u32(file, opt + 0x6c) as usize;
    if num_sections == 0 || num_sections > 16 {
        fail(b"bad section count");
    }
    if size_of_image == 0 || size_of_image > 64 * 1024 * 1024 {
        fail(b"bad SizeOfImage");
    }
    if entry_rva >= size_of_image || size_of_headers > len {
        fail(b"bad entry point or headers");
    }
    if num_dirs > 5 {
        // Data directory 5 is the base relocation table.
        let reloc = opt + 0x70 + 5 * 8;
        if reloc + 8 <= opt + opt_size && rd_u32(file, reloc + 4) != 0 {
            fail(b"PE relocations are not supported by this loader");
        }
    }

    // Map the whole image at its preferred base.
    let addr = unsafe {
        syscall6(
            SYS_MMAP,
            image_base as usize,
            size_of_image as usize,
            PROT_READ | PROT_WRITE | PROT_EXEC,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
            usize::MAX,
            0,
        )
    };
    if addr < 0 || addr as u64 != image_base {
        fail(b"mmap at ImageBase failed");
    }

    // Copy headers.
    unsafe {
        core::ptr::copy_nonoverlapping(
            file.as_ptr(),
            image_base as usize as *mut u8,
            size_of_headers,
        );
    }

    let sec_table = opt + opt_size;
    if sec_table + num_sections * 40 > len {
        fail(b"section table outside file");
    }
    for i in 0..num_sections {
        let sh = sec_table + i * 40;
        let vsize = rd_u32(file, sh + 8) as u64;
        let rva = rd_u32(file, sh + 12) as u64;
        let raw_size = rd_u32(file, sh + 16) as usize;
        let raw_ptr = rd_u32(file, sh + 20) as usize;
        if raw_size != 0 && raw_ptr + raw_size > len {
            fail(b"section data outside file");
        }
        if rva + vsize > size_of_image {
            fail(b"section outside image");
        }
        let copy_len = core::cmp::min(vsize as usize, raw_size);
        if copy_len != 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    file.as_ptr().add(raw_ptr),
                    (image_base + rva) as usize as *mut u8,
                    copy_len,
                );
            }
        }
    }

    // Last Linux syscall: switch this task to the NT syscall personality
    // (x86-64 syscall 463, EMBER_SYSCALL_PERSONALITY).
    let rc = unsafe {
        syscall6(
            SYS_EMBER_SYSCALL_PERSONALITY,
            EMBER_PERSONALITY_NT,
            0,
            0,
            0,
            0,
            0,
        )
    };
    if rc != 0 {
        fail(b"syscall(EMBER_SYSCALL_PERSONALITY, NT) failed");
    }

    // From here on only NT syscalls are valid for this task.
    let entry_addr = (image_base + entry_rva) as usize;
    let entry: extern "C" fn() -> ! = unsafe { core::mem::transmute(entry_addr) };
    // The PE exits with NtTerminateProcess and never returns here.
    entry();
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    fail(b"panic in loader");
}

// Freestanding helpers normally supplied by libc; the loader is no_std.
#[no_mangle]
pub unsafe extern "C" fn memcpy(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let d = dst as *mut u8;
    let s = src as *const u8;
    let mut i = 0;
    while i < n {
        *d.add(i) = *s.add(i);
        i += 1;
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memmove(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let d = dst as *mut u8;
    let s = src as *const u8;
    if (d as usize) < (s as usize) {
        let mut i = 0;
        while i < n {
            *d.add(i) = *s.add(i);
            i += 1;
        }
    } else {
        let mut i = n;
        while i > 0 {
            i -= 1;
            *d.add(i) = *s.add(i);
        }
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memset(
    dst: *mut core::ffi::c_void,
    c: i32,
    n: usize,
) -> *mut core::ffi::c_void {
    let d = dst as *mut u8;
    let mut i = 0;
    while i < n {
        *d.add(i) = c as u8;
        i += 1;
    }
    dst
}

#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

