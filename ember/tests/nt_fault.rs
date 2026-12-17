#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}

macro_rules! stub {
    ($name:ident, $nr:expr) => {
        concat!(
            ".globl ", stringify!($name), "\n",
            stringify!($name), ":\n",
            "  mov r10, rcx\n",
            "  mov eax, ", $nr, "\n",
            "  syscall\n",
            "  ret\n",
        )
    };
}

global_asm!(
    ".intel_syntax noprefix",
    stub!(nt_create_file, 0x55),
    stub!(nt_write_file, 0x08),
    stub!(nt_close, 0x0f),
    stub!(nt_raise_exception, 0x168),
    ".att_syntax prefix",
);

#[repr(C)]
struct UnicodeString { length: u16, max: u16, pad: u32, buffer: *const u16 }
#[repr(C)]
struct ObjectAttributes {
    length: u32, pad: u32, root: u64, name: *const UnicodeString,
    attrs: u32, pad2: u32, sd: u64, qos: u64,
}
#[repr(C)]
struct IoStatusBlock { status: u64, info: u64 }

extern "system" {
    fn nt_create_file(out: *mut u64, access: u32, oa: *const ObjectAttributes,
        iosb: *mut IoStatusBlock, alloc: *const i64, attr: u32, share: u32,
        disp: u32, opts: u32, ea: *const u8, ealen: u32) -> u32;
    fn nt_write_file(h: u64, ev: u64, apc: u64, actx: u64, iosb: *mut IoStatusBlock,
        buf: *const u8, len: u32, off: *const i64, key: *const u32) -> u32;
    fn nt_raise_exception(rec: *const u8, ctx: *const u8, first: u8, numargs: u32, args: *const u64) -> u32;
}

#[no_mangle]
pub unsafe extern "system" fn entry() -> ! {
    let path = [
        b'\\' as u16, b'?' as u16, b'?' as u16, b'\\' as u16,
        b'C' as u16, b'O' as u16, b'N' as u16, b'O' as u16, b'U' as u16, b'T' as u16, b'$' as u16,
    ];
    let us = UnicodeString { length: 22, max: 22, pad: 0, buffer: path.as_ptr() };
    let oa = ObjectAttributes { length: 48, pad: 0, root: 0, name: &us, attrs: 0x40, pad2: 0, sd: 0, qos: 0 };
    let mut iosb = IoStatusBlock { status: 0, info: 0 };
    let mut con = 0u64;
    let _ = nt_create_file(&mut con, 3, &oa, &mut iosb, core::ptr::null(), 0, 3, 1, 0x20, core::ptr::null(), 0);
    let msg = b"FAULT TEST: raising a Windows exception through NtRaiseException\n";
    let _ = nt_write_file(con, 0, 0, 0, &mut iosb, msg.as_ptr(), msg.len() as u32, core::ptr::null(), core::ptr::null());
    // ExceptionRecord: code 0xE06D7363 (MSVC C++ exception), flags 0, record 0,
    // address 0, number params 0.
    let mut rec = [0u8; 0x60];
    let code = 0xE06D7363u32.to_le_bytes();
    let mut k = 0usize;
    while k < 4 { rec[k] = code[k]; k += 1; }
    let _ = nt_raise_exception(rec.as_ptr(), core::ptr::null(), 1, 0, core::ptr::null());
    // If the exception call returned unexpectedly, trigger a real #PF fault.
    let p = 8usize as *mut u64;
    *p = 0xDEAD;
    loop {}
}
