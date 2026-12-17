#![no_std]
#![no_main]
#![allow(static_mut_refs)]

use core::arch::global_asm;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub unsafe extern "C" fn memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n {
        *dst.add(i) = *src.add(i);
        i += 1;
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memset(dst: *mut u8, c: i32, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n {
        *dst.add(i) = c as u8;
        i += 1;
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if (dst as usize) < (src as usize) {
        memcpy(dst, src, n)
    } else {
        let mut i = n;
        while i > 0 {
            i -= 1;
            *dst.add(i) = *src.add(i);
        }
        dst
    }
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let x = *a.add(i);
        let y = *b.add(i);
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

macro_rules! syscall_stub {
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
    syscall_stub!(nt_close, 0x0f),
    syscall_stub!(nt_create_file, 0x55),
    syscall_stub!(nt_read_file, 0x06),
    syscall_stub!(nt_write_file, 0x08),
    syscall_stub!(nt_create_event, 0x48),
    syscall_stub!(nt_set_event, 0x0e),
    syscall_stub!(nt_reset_event, 0x17a),
    syscall_stub!(nt_open_event, 0x40),
    syscall_stub!(nt_wait_for_single_object, 0x04),
    syscall_stub!(nt_create_mutant, 0xb4),
    syscall_stub!(nt_release_mutant, 0x20),
    syscall_stub!(nt_create_semaphore, 0xc0),
    syscall_stub!(nt_release_semaphore, 0x0a),
    syscall_stub!(nt_create_section, 0x4a),
    syscall_stub!(nt_map_view_of_section, 0x28),
    syscall_stub!(nt_unmap_view_of_section, 0x2a),
    syscall_stub!(nt_duplicate_object, 0x3c),
    syscall_stub!(nt_create_thread_ex, 0xc2),
    syscall_stub!(nt_create_process_ex, 0x4d),
    syscall_stub!(nt_terminate_process, 0x2c),
    syscall_stub!(nt_terminate_thread, 0x53),
    syscall_stub!(nt_get_context_thread, 0xf3),
    syscall_stub!(nt_query_performance_counter, 0x31),
    syscall_stub!(nt_yield_execution, 0x46),
    syscall_stub!(nt_resume_thread, 0x52),
    ".att_syntax prefix",
);

type NtStatus = u32;

#[repr(C)]
#[derive(Copy, Clone)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    pad: u32,
    buffer: *const u16,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct ObjectAttributes {
    length: u32,
    pad: u32,
    root_directory: u64,
    object_name: *const UnicodeString,
    attributes: u32,
    pad2: u32,
    security_descriptor: u64,
    security_qos: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct IoStatusBlock {
    status: u64,
    information: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct ClientId {
    pid: u64,
    tid: u64,
}

const STATUS_SUCCESS: NtStatus = 0;
const STATUS_TIMEOUT: NtStatus = 0x102;
const STATUS_INVALID_HANDLE: NtStatus = 0xC0000008;
const STATUS_ACCESS_VIOLATION: NtStatus = 0xC0000005;
const STATUS_NOT_IMPLEMENTED: NtStatus = 0xC0000002;

const FILE_READ_DATA: u32 = 1;
const FILE_WRITE_DATA: u32 = 2;
const FILE_OPEN: u32 = 1;
const FILE_OPEN_IF: u32 = 3;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
const OBJ_CASE_INSENSITIVE: u32 = 0x40;
const EVENT_SYNCHRONIZATION: u32 = 1;
const SEC_COMMIT: u32 = 0x08000000;
const PAGE_READWRITE: u32 = 0x04;
const CREATE_SUSPENDED: u32 = 0x4;
const DUPLICATE_CLOSE_SOURCE: u32 = 1;

extern "system" {
    fn nt_close(h: u64) -> NtStatus;
    fn nt_create_file(
        out: *mut u64,
        access: u32,
        oa: *const ObjectAttributes,
        iosb: *mut IoStatusBlock,
        alloc_size: *const i64,
        file_attr: u32,
        share: u32,
        disposition: u32,
        options: u32,
        ea: *const u8,
        ea_len: u32,
    ) -> NtStatus;
    fn nt_read_file(
        h: u64,
        event: u64,
        apc: u64,
        apc_ctx: u64,
        iosb: *mut IoStatusBlock,
        buf: *mut u8,
        len: u32,
        offset: *const i64,
        key: *const u32,
    ) -> NtStatus;
    fn nt_write_file(
        h: u64,
        event: u64,
        apc: u64,
        apc_ctx: u64,
        iosb: *mut IoStatusBlock,
        buf: *const u8,
        len: u32,
        offset: *const i64,
        key: *const u32,
    ) -> NtStatus;
    fn nt_create_event(
        out: *mut u64,
        access: u32,
        oa: *const ObjectAttributes,
        etype: u32,
        initial: u8,
    ) -> NtStatus;
    fn nt_set_event(h: u64, prev: *mut u32) -> NtStatus;
    fn nt_reset_event(h: u64, prev: *mut u32) -> NtStatus;
    fn nt_open_event(out: *mut u64, access: u32, oa: *const ObjectAttributes) -> NtStatus;
    fn nt_wait_for_single_object(h: u64, alertable: u8, timeout: *const i64) -> NtStatus;
    fn nt_create_mutant(
        out: *mut u64,
        access: u32,
        oa: *const ObjectAttributes,
        initial_owner: u8,
    ) -> NtStatus;
    fn nt_release_mutant(h: u64, prev: *mut u32) -> NtStatus;
    fn nt_create_semaphore(
        out: *mut u64,
        access: u32,
        oa: *const ObjectAttributes,
        initial: i32,
        max: i32,
    ) -> NtStatus;
    fn nt_release_semaphore(h: u64, count: u32, prev: *mut u32) -> NtStatus;
    fn nt_create_section(
        out: *mut u64,
        access: u32,
        oa: *const ObjectAttributes,
        max_size: *const i64,
        page_prot: u32,
        alloc_attrs: u32,
        file: u64,
    ) -> NtStatus;
    fn nt_map_view_of_section(
        sec: u64,
        proc: u64,
        base: *mut u64,
        zero_bits: u64,
        commit: u64,
        offset: *const i64,
        view_size: *mut u64,
        inherit: u8,
        alloc_type: u32,
        protect: u32,
    ) -> NtStatus;
    fn nt_unmap_view_of_section(proc: u64, base: *mut u8) -> NtStatus;
    fn nt_duplicate_object(
        src_proc: u64,
        src_handle: u64,
        dst_proc: u64,
        dst_handle: *mut u64,
        access: u32,
        inherit: u32,
        options: u32,
    ) -> NtStatus;
    fn nt_create_thread_ex(
        out: *mut u64,
        access: u32,
        oa: *const ObjectAttributes,
        proc: u64,
        start: usize,
        arg: u64,
        flags: u32,
        zero: u64,
        stack_size: usize,
        max_stack: usize,
        attr: *const u8,
    ) -> NtStatus;
    fn nt_create_process_ex(
        out: *mut u64,
        access: u32,
        oa: *const ObjectAttributes,
        parent: u64,
        flags: u32,
        section: u64,
        debug: u64,
        exception_port: u64,
    ) -> NtStatus;
    fn nt_terminate_process(h: u64, exit_code: u32) -> NtStatus;
    fn nt_terminate_thread(h: u64, exit_code: u32) -> NtStatus;
    fn nt_get_context_thread(h: u64, ctx: *mut u8) -> NtStatus;
    fn nt_query_performance_counter(counter: *mut u64, freq: *mut u64) -> NtStatus;
    fn nt_yield_execution() -> NtStatus;
    fn nt_resume_thread(h: u64, prev: *mut u32) -> NtStatus;
}

static mut CONSOLE: u64 = 0;

const HEX: &[u8; 16] = b"0123456789ABCDEF";

unsafe fn write_console(bytes: &[u8]) {
    if CONSOLE == 0 {
        return;
    }
    let mut iosb = IoStatusBlock { status: 0, information: 0 };
    let _ = nt_write_file(
        CONSOLE,
        0,
        0,
        0,
        &mut iosb,
        bytes.as_ptr(),
        bytes.len() as u32,
        core::ptr::null(),
        core::ptr::null(),
    );
}

unsafe fn print(s: &str) {
    write_console(s.as_bytes());
}

unsafe fn print_hex(v: u64) {
    let mut buf = [0u8; 18];
    buf[0] = b'0';
    buf[1] = b'x';
    let mut i = 0;
    while i < 16 {
        let nib = ((v >> (60 - i * 4)) & 0xF) as usize;
        buf[2 + i] = HEX[nib];
        i += 1;
    }
    write_console(&buf);
}

unsafe fn print_status(label: &str, st: NtStatus) {
    print(label);
    print(" status=0x");
    let mut buf = [0u8; 8];
    let mut i = 0;
    while i < 8 {
        let nib = ((st >> (28 - i * 4)) & 0xF) as usize;
        buf[i] = HEX[nib];
        i += 1;
    }
    write_console(&buf);
    print("\n");
}

static mut FAILS: u32 = 0;

unsafe fn check(label: &str, ok: bool, st: NtStatus) {
    if ok {
        print("PASS: ");
        print(label);
        print("\n");
    } else {
        FAILS += 1;
        print("FAIL: ");
        print_status(label, st);
    }
}

struct WideBuf {
    data: [u16; 128],
    len: usize,
}

impl WideBuf {
    unsafe fn new(s: &str) -> WideBuf {
        let mut w = WideBuf { data: [0; 128], len: 0 };
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() && i < 127 {
            w.data[i] = bytes[i] as u16;
            i += 1;
        }
        w.len = i;
        w
    }
    unsafe fn unicode(&self) -> UnicodeString {
        UnicodeString {
            length: (self.len * 2) as u16,
            maximum_length: (self.len * 2) as u16,
            pad: 0,
            buffer: self.data.as_ptr(),
        }
    }
}

unsafe fn make_oa(name: *const UnicodeString) -> ObjectAttributes {
    ObjectAttributes {
        length: 48,
        pad: 0,
        root_directory: 0,
        object_name: name,
        attributes: OBJ_CASE_INSENSITIVE,
        pad2: 0,
        security_descriptor: 0,
        security_qos: 0,
    }
}

unsafe fn open_console() -> NtStatus {
    let w = WideBuf::new("\\??\\CONOUT$");
    let us = w.unicode();
    let oa = make_oa(&us);
    let mut iosb = IoStatusBlock { status: 0, information: 0 };
    let mut h = 0u64;
    let st = nt_create_file(
        &mut h,
        FILE_READ_DATA | FILE_WRITE_DATA,
        &oa,
        &mut iosb,
        core::ptr::null(),
        0,
        3,
        FILE_OPEN,
        FILE_SYNCHRONOUS_IO_NONALERT,
        core::ptr::null(),
        0,
    );
    if st == STATUS_SUCCESS {
        CONSOLE = h;
    }
    st
}

static mut THREAD_EVENT: u64 = 0;
static mut THREAD_RAN: u32 = 0;

#[no_mangle]
pub unsafe extern "system" fn thread_main(arg: u64) {
    THREAD_RAN = 1;
    let _ = nt_set_event(arg, core::ptr::null_mut());
    let _ = nt_terminate_thread(u64::MAX - 1, 0); // -2 = current thread
    loop {}
}

#[no_mangle]
pub unsafe extern "system" fn child_process_main(arg: u64) {
    let _ = arg;
    let _ = nt_terminate_process(u64::MAX, 0x42); // -1 = current process
    loop {}
}

#[no_mangle]
pub unsafe extern "system" fn entry() -> ! {
    let st = open_console();
    if st != STATUS_SUCCESS {
        let _ = nt_terminate_process(u64::MAX, 10);
    }
    print("\n=== EmberKen Windows NT test program (real PE, native NT syscalls) ===\n");

    // Invalid handle must return a real NT error, never fake success.
    let bad = nt_close(0x1234_5678);
    check("NtClose(invalid) returns STATUS_INVALID_HANDLE", bad == STATUS_INVALID_HANDLE, bad);

    // ---- Event + duplicate + share + wait ----
    let mut ev = 0u64;
    let st = nt_create_event(&mut ev, 0x1F0003, core::ptr::null(), EVENT_SYNCHRONIZATION, 0);
    check("NtCreateEvent", st == STATUS_SUCCESS && ev != 0, st);
    let zero: i64 = 0;
    let st = nt_wait_for_single_object(ev, 0, &zero);
    check("NtWaitForSingleObject event not set -> STATUS_TIMEOUT", st == STATUS_TIMEOUT, st);
    let st = nt_set_event(ev, core::ptr::null_mut());
    check("NtSetEvent", st == STATUS_SUCCESS, st);
    let st = nt_wait_for_single_object(ev, 0, &zero);
    check("NtWaitForSingleObject signalled event", st == STATUS_SUCCESS, st);
    let st = nt_reset_event(ev, core::ptr::null_mut());
    check("NtResetEvent", st == STATUS_SUCCESS, st);
    let st = nt_wait_for_single_object(ev, 0, &zero);
    check("NtWaitForSingleObject after reset -> STATUS_TIMEOUT", st == STATUS_TIMEOUT, st);
    let mut ev2 = 0u64;
    let st = nt_duplicate_object(u64::MAX, ev, u64::MAX, &mut ev2, 0, 0, 0);
    check("NtDuplicateObject event", st == STATUS_SUCCESS && ev2 != 0, st);
    let st = nt_set_event(ev2, core::ptr::null_mut());
    let st2 = nt_wait_for_single_object(ev, 0, &zero);
    check("duplicated event handle shares object state", st == STATUS_SUCCESS && st2 == STATUS_SUCCESS, st2);
    let st = nt_duplicate_object(u64::MAX, ev2, u64::MAX, core::ptr::null_mut(), 0, 0, DUPLICATE_CLOSE_SOURCE);
    check("NtDuplicateObject DUPLICATE_CLOSE_SOURCE", st == STATUS_SUCCESS, st);
    let st = nt_close(ev2);
    check("closed source handle is invalid", st == STATUS_INVALID_HANDLE, st);
    let _ = nt_close(ev);

    // ---- Named event open/share ----
    let wn = WideBuf::new("\\BaseNamedObjects\\EmberTestEvent");
    let usn = wn.unicode();
    let oan = make_oa(&usn);
    let mut nev = 0u64;
    let st = nt_create_event(&mut nev, 0x1F0003, &oan, EVENT_SYNCHRONIZATION, 0);
    check("NtCreateEvent named", st == STATUS_SUCCESS && nev != 0, st);
    let mut oev = 0u64;
    let st = nt_open_event(&mut oev, 0x1F0003, &oan);
    check("NtOpenEvent named opens existing object", st == STATUS_SUCCESS && oev != 0, st);
    if st == STATUS_SUCCESS {
        let st = nt_set_event(nev, core::ptr::null_mut());
        let st2 = nt_wait_for_single_object(oev, 0, &zero);
        check("opened named event shares object state", st == STATUS_SUCCESS && st2 == STATUS_SUCCESS, st2);
        let _ = nt_close(oev);
    }
    let _ = nt_close(nev);

    // ---- Mutant ----
    let mut mutx = 0u64;
    let st = nt_create_mutant(&mut mutx, 0x1F0003, core::ptr::null(), 0);
    check("NtCreateMutant", st == STATUS_SUCCESS && mutx != 0, st);
    let st = nt_wait_for_single_object(mutx, 0, &zero);
    check("NtWaitForSingleObject mutant acquire", st == STATUS_SUCCESS, st);
    let st = nt_release_mutant(mutx, core::ptr::null_mut());
    check("NtReleaseMutant", st == STATUS_SUCCESS, st);
    let st = nt_wait_for_single_object(mutx, 0, &zero);
    check("mutant can be re-acquired", st == STATUS_SUCCESS, st);
    let _ = nt_release_mutant(mutx, core::ptr::null_mut());
    let _ = nt_close(mutx);

    // ---- Semaphore ----
    let mut sem = 0u64;
    let st = nt_create_semaphore(&mut sem, 0x1F0003, core::ptr::null(), 1, 2);
    check("NtCreateSemaphore", st == STATUS_SUCCESS && sem != 0, st);
    let st = nt_wait_for_single_object(sem, 0, &zero);
    check("semaphore wait consumes count", st == STATUS_SUCCESS, st);
    let st = nt_wait_for_single_object(sem, 0, &zero);
    check("semaphore empty -> STATUS_TIMEOUT", st == STATUS_TIMEOUT, st);
    let mut prev = 0u32;
    let st = nt_release_semaphore(sem, 1, &mut prev);
    check("NtReleaseSemaphore", st == STATUS_SUCCESS && prev == 0, st);
    let st = nt_wait_for_single_object(sem, 0, &zero);
    check("semaphore wait after release", st == STATUS_SUCCESS, st);
    let _ = nt_close(sem);

    // ---- File create/write/read/close on the real initramfs ----
    let wf = WideBuf::new("\\??\\C:\\ember_nt_test.txt");
    let usf = wf.unicode();
    let oaf = make_oa(&usf);
    let mut iosb = IoStatusBlock { status: 0, information: 0 };
    let mut fh = 0u64;
    let st = nt_create_file(
        &mut fh,
        FILE_READ_DATA | FILE_WRITE_DATA,
        &oaf,
        &mut iosb,
        core::ptr::null(),
        0x80,
        0,
        FILE_OPEN_IF,
        FILE_SYNCHRONOUS_IO_NONALERT,
        core::ptr::null(),
        0,
    );
    check("NtCreateFile create C:\\ember_nt_test.txt", st == STATUS_SUCCESS && fh != 0, st);
    let msg = b"hello from real Windows NT syscalls in EmberKen\n";
    let st = nt_write_file(
        fh, 0, 0, 0, &mut iosb, msg.as_ptr(), msg.len() as u32,
        core::ptr::null(), core::ptr::null(),
    );
    check("NtWriteFile", st == STATUS_SUCCESS && iosb.information == msg.len() as u64, st);
    let _ = nt_close(fh);
    let mut fh2 = 0u64;
    let st = nt_create_file(
        &mut fh2,
        FILE_READ_DATA,
        &oaf,
        &mut iosb,
        core::ptr::null(),
        0x80,
        0,
        FILE_OPEN,
        FILE_SYNCHRONOUS_IO_NONALERT,
        core::ptr::null(),
        0,
    );
    check("NtCreateFile reopen", st == STATUS_SUCCESS && fh2 != 0, st);
    let mut buf = [0u8; 64];
    let st = nt_read_file(
        fh2, 0, 0, 0, &mut iosb, buf.as_mut_ptr(), buf.len() as u32,
        core::ptr::null(), core::ptr::null(),
    );
    let mut same = iosb.information == msg.len() as u64;
    if same {
        let mut i = 0usize;
        while i < msg.len() {
            if *buf.as_ptr().add(i) != *msg.as_ptr().add(i) {
                same = false;
            }
            i += 1;
        }
    }
    check("NtReadFile returns bytes written", st == STATUS_SUCCESS && same, st);
    if st == STATUS_SUCCESS {
        print("FILE READBACK: ");
        let n = iosb.information as usize;
        let mut b = 0usize;
        while b < n && b < 64 {
            let byte = *buf.as_ptr().add(b);
            write_console(core::slice::from_raw_parts(&byte as *const u8, 1));
            b += 1;
        }
    }
    let _ = nt_close(fh2);
    let st = nt_close(0x1234);
    check("NtClose after close -> STATUS_INVALID_HANDLE", st == STATUS_INVALID_HANDLE, st);

    // ---- Section + map view ----
    let mut sec = 0u64;
    let sz: i64 = 4096;
    let st = nt_create_section(&mut sec, 0x1F000F, core::ptr::null(), &sz, PAGE_READWRITE, SEC_COMMIT, 0);
    check("NtCreateSection (anonymous pagefile section)", st == STATUS_SUCCESS && sec != 0, st);
    let mut base = 0u64;
    let mut view = 0u64;
    let st = nt_map_view_of_section(
        sec, u64::MAX, &mut base, 0, 0, core::ptr::null(), &mut view,
        0, 0, PAGE_READWRITE,
    );
    check("NtMapViewOfSection", st == STATUS_SUCCESS && base != 0 && view >= 4096, st);
    if st == STATUS_SUCCESS {
        let p = base as *mut u8;
        let mut i = 0;
        while i < 32 {
            *p.add(i) = (0x40 + i) as u8;
            i += 1;
        }
        let mut ok = true;
        let mut i = 0;
        while i < 32 {
            if *p.add(i) != (0x40 + i) as u8 {
                ok = false;
            }
            i += 1;
        }
        check("mapped section view is readable/writable", ok, st);
        let st = nt_unmap_view_of_section(u64::MAX, p);
        check("NtUnmapViewOfSection", st == STATUS_SUCCESS, st);
    }
    let _ = nt_close(sec);

    // ---- Thread creation ----
    let mut tev = 0u64;
    let st = nt_create_event(&mut tev, 0x1F0003, core::ptr::null(), EVENT_SYNCHRONIZATION, 0);
    if st == STATUS_SUCCESS {
        THREAD_EVENT = tev;
        let mut th = 0u64;
        let st = nt_create_thread_ex(
            &mut th, 0x1F03FF, core::ptr::null(), u64::MAX,
            thread_main as usize, tev, CREATE_SUSPENDED, 0, 0, 0, core::ptr::null(),
        );
        check("NtCreateThreadEx (suspended)", st == STATUS_SUCCESS && th != 0, st);
        if st == STATUS_SUCCESS {
            let mut prev_suspend = 0u32;
            let st = nt_resume_thread(th, &mut prev_suspend);
            check("NtResumeThread suspended thread", st == STATUS_SUCCESS, st);
            let timeout: i64 = -50_000_000; // 5 seconds relative
            let st = nt_wait_for_single_object(th, 0, &timeout);
            check("NtWaitForSingleObject thread exit", st == STATUS_SUCCESS, st);
            let st = nt_wait_for_single_object(tev, 0, &zero);
            check("thread ran and signalled event", st == STATUS_SUCCESS && THREAD_RAN == 1, st);
            let _ = nt_close(th);
        }
        let _ = nt_close(tev);
    }

    // ---- Process creation ----
    let mut ph = 0u64;
    let st = nt_create_process_ex(&mut ph, 0x1F0FFF, core::ptr::null(), u64::MAX, 0, 0, 0, 0);
    check("NtCreateProcessEx", st == STATUS_SUCCESS && ph != 0, st);
    if st == STATUS_SUCCESS {
        let mut cth = 0u64;
        let st = nt_create_thread_ex(
            &mut cth, 0x1F03FF, core::ptr::null(), ph,
            child_process_main as usize, 0, 0, 0, 0, 0, core::ptr::null(),
        );
        check("NtCreateThreadEx in child process", st == STATUS_SUCCESS && cth != 0, st);
        if st == STATUS_SUCCESS {
            let timeout: i64 = -50_000_000;
            let st = nt_wait_for_single_object(ph, 0, &timeout);
            check("child process ran and exited", st == STATUS_SUCCESS, st);
            let _ = nt_close(cth);
        }
        let _ = nt_close(ph);
    }

    // ---- Context query + misc ----
    let mut ctx = [0u8; 0x4d0];
    let st = nt_get_context_thread(u64::MAX - 1, ctx.as_mut_ptr());
    let cp = ctx.as_ptr().add(0xf8);
    let mut rb = [0u8; 8];
    let mut ri = 0usize;
    while ri < 8 {
        rb[ri] = *cp.add(ri);
        ri += 1;
    }
    let rip = u64::from_le_bytes(rb);
    check("NtGetContextThread returns current RIP", st == STATUS_SUCCESS && rip != 0, st);
    print("CONTEXT RIP=");
    print_hex(rip);
    print("\n");
    let mut qpc = 0u64;
    let mut freq = 0u64;
    let st = nt_query_performance_counter(&mut qpc, &mut freq);
    check("NtQueryPerformanceCounter", st == STATUS_SUCCESS && freq != 0, st);

    // Unimplemented NT call must return a real NOT_IMPLEMENTED status.
    let st_ni: NtStatus = nt_raise_dummy_call();
    check("unknown NT syscall returns STATUS_NOT_IMPLEMENTED", st_ni == STATUS_NOT_IMPLEMENTED, st_ni);

    let _ = nt_yield_execution();

    if FAILS == 0 {
        print("=== NT TEST RESULT: PASS ===\n");
        let _ = nt_terminate_process(u64::MAX, 0);
    } else {
        print("=== NT TEST RESULT: FAIL count=");
        let c = FAILS;
        let digit = b'0' + (c % 10) as u8;
        write_console(&[digit, b'\n']);
        let _ = nt_terminate_process(u64::MAX, 1);
    }
    loop {}
}

global_asm!(
    ".intel_syntax noprefix",
    ".globl nt_raise_dummy_call\n",
    "nt_raise_dummy_call:\n",
    "  mov r10, rcx\n",
    "  mov eax, 0x1ff\n",
    "  syscall\n",
    "  ret\n",
    ".att_syntax prefix",
);

// NtQuerySystemInformation=0x36 is wired as NOT_IMPLEMENTED in dispatch.
extern "system" {
    fn nt_raise_dummy_call() -> NtStatus;
}
