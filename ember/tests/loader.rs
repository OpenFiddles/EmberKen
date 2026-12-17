#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub unsafe extern "C" fn memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n { *dst.add(i) = *src.add(i); i += 1; }
    dst
}
#[no_mangle]
pub unsafe extern "C" fn memset(dst: *mut u8, c: i32, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n { *dst.add(i) = c as u8; i += 1; }
    dst
}
#[no_mangle]
pub unsafe extern "C" fn memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if (dst as usize) < (src as usize) { memcpy(dst, src, n) } else {
        let mut i = n; while i > 0 { i -= 1; *dst.add(i) = *src.add(i); } dst
    }
}
#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let x = *a.add(i); let y = *b.add(i);
        if x != y { return x as i32 - y as i32; }
        i += 1;
    }
    0
}

#[inline(always)]
unsafe fn syscall3(nr: usize, a: usize, b: usize, c: usize) -> isize {
    let ret: isize;
    asm!(
        "syscall",
        inlateout("rax") nr as isize => ret,
        in("rdi") a, in("rsi") b, in("rdx") c,
        lateout("rcx") _, lateout("r11") _,
        options(nostack)
    );
    ret
}

#[inline(always)]
unsafe fn syscall2(nr: usize, a: usize, b: usize) -> isize {
    let ret: isize;
    asm!(
        "syscall",
        inlateout("rax") nr as isize => ret,
        in("rdi") a, in("rsi") b,
        lateout("rcx") _, lateout("r11") _,
        options(nostack)
    );
    ret
}

#[inline(always)]
unsafe fn syscall6(nr: usize, a: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> isize {
    let ret: isize;
    asm!(
        "syscall",
        inlateout("rax") nr as isize => ret,
        in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d, in("r8") e, in("r9") f,
        lateout("rcx") _, lateout("r11") _,
        options(nostack)
    );
    ret
}

unsafe fn die(code: i32) -> ! {
    syscall2(231, code as usize, 0); // exit_group
    loop {}
}

unsafe fn puts(s: &str) {
    syscall3(1, 2, s.as_ptr() as usize, s.len()); // write fd 2
}

unsafe fn puthex(v: u64) {
    let hex = b"0123456789ABCDEF";
    let mut b = [0u8; 18];
    b[0] = b'0'; b[1] = b'x';
    let mut i = 0;
    while i < 16 { b[2 + i] = hex[((v >> (60 - i * 4)) & 0xF) as usize]; i += 1; }
    syscall3(1, 2, b.as_ptr() as usize, 18);
}

fn rd32(p: *const u8, off: usize) -> u32 {
    unsafe { u32::from_le_bytes([*p.add(off), *p.add(off + 1), *p.add(off + 2), *p.add(off + 3)]) }
}
fn rd16(p: *const u8, off: usize) -> u16 {
    unsafe { u16::from_le_bytes([*p.add(off), *p.add(off + 1)]) }
}
fn rd64(p: *const u8, off: usize) -> u64 {
    unsafe {
        let mut b = [0u8; 8];
        let mut i = 0;
        while i < 8 { b[i] = *p.add(off + i); i += 1; }
        u64::from_le_bytes(b)
    }
}

#[inline(never)]
unsafe fn loader_main(sp: *const u64) -> ! {
    let argc = *sp as usize;
    if argc < 2 {
        puts("loader: usage: loader <pe-file>\n");
        die(2);
    }
    let argv = sp.add(1) as *const *const u8;
    let path = *argv.add(1);
    // openat(AT_FDCWD, path, O_RDONLY)
    let fd = syscall3(257, (-100isize) as usize, path as usize, 0);
    if fd < 0 {
        puts("loader: cannot open PE file\n");
        die(3);
    }
    // mmap 16MB buffer for the file
    let filebuf = syscall6(9, 0, 16 << 20, 3, 0x22, (-1isize) as usize, 0);
    if filebuf < 0 { puts("loader: mmap filebuf failed\n"); die(4); }
    let mut total = 0usize;
    loop {
        let n = syscall3(0, fd as usize, (filebuf as usize + total), (16 << 20) - total);
        if n <= 0 { break; }
        total += n as usize;
    }
    syscall3(3, fd as usize, 0, 0); // close
    let img = filebuf as *const u8;
    if total < 0x100 || *img != b'M' || *img.add(1) != b'Z' {
        puts("loader: not a PE file\n");
        die(5);
    }
    let pe = rd32(img, 0x3c) as usize;
    if pe + 0x100 > total || rd32(img, pe) != 0x0000_4550 {
        puts("loader: bad PE signature\n");
        die(6);
    }
    let coff = pe + 4;
    let nsec = rd16(img, coff + 2) as usize;
    let optsize = rd16(img, coff + 16) as usize;
    let opt = coff + 20;
    if rd16(img, opt) != 0x20b {
        puts("loader: not PE32+\n");
        die(7);
    }
    let entry_rva = rd32(img, opt + 16) as u64;
    let image_base = rd64(img, opt + 24);
    let size_of_image = rd32(img, opt + 56) as usize;
    let size_of_headers = rd32(img, opt + 60) as usize;
    let secs = opt + optsize;
    let map = syscall6(9, image_base as usize, size_of_image, 7, 0x32, (-1isize) as usize, 0); // MAP_PRIVATE|ANON|FIXED
    if map < 0 || map as u64 != image_base {
        puts("loader: mmap image failed err=");
        // print -errno roughly as hex of the pointer value
        puthex((-map) as u64);
        puts("\n");
        die(8);
    }
    let dst = image_base as *mut u8;
    let mut i = 0usize;
    while i < size_of_headers.min(total) { *dst.add(i) = *img.add(i); i += 1; }
    let mut s = 0usize;
    while s < nsec {
        let sh = secs + s * 40;
        if sh + 40 > total { break; }
        let vsize = rd32(img, sh + 8) as usize;
        let va = rd32(img, sh + 12) as usize;
        let rawsize = rd32(img, sh + 16) as usize;
        let rawptr = rd32(img, sh + 20) as usize;
        let copy = rawsize.min(vsize.max(rawsize));
        let mut k = 0usize;
        while k < copy && rawptr + k < total && va + k < size_of_image {
            *dst.add(va + k) = *img.add(rawptr + k);
            k += 1;
        }
        s += 1;
    }
    let entry = (image_base + entry_rva) as usize;
    // Map a 1MB stack for Windows code with a 16-byte aligned top.
    let stk = syscall6(9, 0, 1 << 20, 3, 0x22, (-1isize) as usize, 0);
    if stk < 0 { puts("loader: mmap stack failed\n"); die(9); }
    let stack_top = ((stk as usize) + (1 << 20) - 16) & !0xF;
    // Switch to the NT personality only now (no more Linux syscalls).
    let old = syscall2(463, 1, 0); // EMBER_SYSCALL_PERSONALITY, EMBER_PERSONALITY_NT
    if old < 0 {
        puts("loader: personality syscall failed\n");
        die(10);
    }
    asm!(
        "mov rsp, {stack}",
        "xor rcx, rcx",
        "call {entry}",
        stack = in(reg) stack_top,
        entry = in(reg) entry,
        options(noreturn)
    );
}

global_asm!(
    ".globl _start",
    "_start:",
    "  mov rdi, rsp",
    "  and rsp, -16",
    "  call {main}",
    main = sym loader_main,
);
