// SPDX-License-Identifier: MIT
// EmberKen macOS personality test: no_std Rust program that opts into
// the macOS personality and drives real Darwin syscalls / Mach traps.
// Build: see build.sh in this directory.

#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr;

core::arch::global_asm!(
    ".globl _start",
    "_start:",
    "xor ebp, ebp",
    "and rsp, -16",
    "call rust_main",
    "ud2"
);

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

const LINUX_SYS_WRITE: usize = 1;
const LINUX_SYS_PERSONALITY: usize = 135;

const EMBERKEN_PERSONALITY_MACOS: usize = 0x1000_0000;

/* Darwin BSD syscall numbers (XNU bsd/kern/syscalls.master). */
const BSD_EXIT: usize = 1;
const BSD_READ: usize = 3;
const BSD_WRITE: usize = 4;
const BSD_GETPID: usize = 20;
const BSD_KQUEUE: usize = 362;
const BSD_KEVENT: usize = 363;

/* XNU Mach trap numbers, invoked as negative syscall numbers. */
const MACH_VM_ALLOCATE: isize = -10;
const MACH_VM_DEALLOCATE: isize = -12;
const MACH_VM_PROTECT: isize = -14;
const MACH_VM_MAP: isize = -15;
const MACH_PORT_ALLOCATE: isize = -16;
const MACH_PORT_DEALLOCATE: isize = -18;
const MACH_PORT_INSERT_RIGHT: isize = -21;
const MACH_REPLY_PORT: isize = -26;
const MACH_TASK_SELF: isize = -28;
const MACH_MSG_TRAP: isize = -31;

const MACH_PORT_RIGHT_RECEIVE: usize = 1;
const MACH_MSG_TYPE_MAKE_SEND: usize = 20;
const MACH_MSG_TYPE_COPY_SEND: usize = 19;
const MACH_SEND_MSG: usize = 0x1;
const MACH_RCV_MSG: usize = 0x2;
const KERN_SUCCESS: isize = 0;

const VM_FLAGS_ANYWHERE: usize = 1;
const VM_PROT_READ: usize = 1;
const VM_PROT_WRITE: usize = 2;

const EVFILT_READ: i16 = -1;
const EVFILT_TIMER: i16 = -7;
const EVFILT_USER: i16 = -10;
const EV_ADD: u16 = 0x0001;
const EV_CLEAR: u16 = 0x0020;
const NOTE_USECONDS: u32 = 0x0002;
const NOTE_TRIGGER: u32 = 0x0100_0000;

#[inline(always)]
unsafe fn linux_syscall3(nr: usize, a: usize, b: usize, c: usize) -> isize {
    let mut rax = nr;
    core::arch::asm!(
        "syscall",
        inout("rax") rax,
        in("rdi") a,
        in("rsi") b,
        in("rdx") c,
        out("rcx") _,
        out("r11") _,
        options(nostack)
    );
    rax as isize
}

#[inline(always)]
unsafe fn linux_personality(p: usize) -> isize {
    linux_syscall3(LINUX_SYS_PERSONALITY, p, 0, 0)
}

/*
 * Darwin syscall ABI: RAX = result, or Darwin errno with CF set.
 * Mach traps return kern_return_t directly in RAX (no CF).
 */
#[inline(always)]
unsafe fn darwin_syscall(
    nr: usize,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
    f: usize,
) -> (isize, bool) {
    let mut rax = nr;
    let flags: usize;
    core::arch::asm!(
        "syscall",
        "pushfq",
        "pop {}",
        out(reg) flags,
        inout("rax") rax,
        in("rdi") a,
        in("rsi") b,
        in("rdx") c,
        in("r10") d,
        in("r8") e,
        in("r9") f,
        out("rcx") _,
        out("r11") _
    );
    (rax as isize, (flags & 1) != 0)
}

#[inline(always)]
unsafe fn mach_trap(nr: isize, a: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> isize {
    let mut rax = nr as usize;
    core::arch::asm!(
        "syscall",
        inout("rax") rax,
        in("rdi") a,
        in("rsi") b,
        in("rdx") c,
        in("r10") d,
        in("r8") e,
        in("r9") f,
        out("rcx") _,
        out("r11") _,
        options(nostack)
    );
    rax as isize
}

unsafe fn write_buf(fd: usize, s: &[u8]) -> isize {
    let (r, cf) = darwin_syscall(BSD_WRITE, fd, s.as_ptr() as usize, s.len(), 0, 0, 0);
    if cf { -r } else { r }
}

unsafe fn write_linux(s: &[u8]) {
    linux_syscall3(LINUX_SYS_WRITE, 1, s.as_ptr() as usize, s.len());
}

struct Out {
    buf: [u8; 160],
    len: usize,
}

impl Out {
    fn new() -> Out {
        Out { buf: [0; 160], len: 0 }
    }
    fn s(&mut self, s: &[u8]) {
        for &b in s {
            if self.len < self.buf.len() {
                self.buf[self.len] = b;
                self.len += 1;
            }
        }
    }
    fn u64(&mut self, mut v: u64) {
        let mut tmp = [0u8; 24];
        let mut n = 0;
        if v == 0 {
            self.s(b"0");
            return;
        }
        while v > 0 && n < tmp.len() {
            tmp[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
        }
        while n > 0 {
            n -= 1;
            let c = [tmp[n]];
            self.s(&c);
        }
    }
    fn i64(&mut self, v: i64) {
        if v < 0 {
            self.s(b"-");
            self.u64((-v) as u64);
        } else {
            self.u64(v as u64);
        }
    }
    fn hex(&mut self, v: u64) {
        self.s(b"0x");
        let mut started = false;
        for i in (0..16).rev() {
            let d = ((v >> (i * 4)) & 0xf) as u8;
            if d != 0 || started || i == 0 {
                started = true;
                let c = [if d < 10 { b'0' + d } else { b'a' + d - 10 }];
                self.s(&c);
            }
        }
    }
}

unsafe fn line(f: impl FnOnce(&mut Out)) {
    let mut o = Out::new();
    f(&mut o);
    o.s(b"\n");
    write_buf(1, &o.buf[..o.len]);
}

unsafe fn line_linux(f: impl FnOnce(&mut Out)) {
    let mut o = Out::new();
    f(&mut o);
    o.s(b"\n");
    linux_syscall3(LINUX_SYS_WRITE, 1, o.buf.as_ptr() as usize, o.len);
}

#[repr(C)]
struct MachMsgHeader {
    bits: u32,
    size: u32,
    remote_port: u32,
    local_port: u32,
    voucher_port: u32,
    id: i32,
}

#[repr(C)]
struct MachMsg {
    hdr: MachMsgHeader,
    payload: u64,
}

#[repr(C)]
struct Kevent {
    ident: u64,
    filter: i16,
    flags: u16,
    fflags: u32,
    data: i64,
    udata: u64,
}

#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

#[no_mangle]
pub unsafe extern "C" fn rust_main() -> ! {
    let mut ok = true;

    write_linux(b"[test] EmberKen macOS personality test (Rust no_std)\n");

    /* A pipe created before switching, used by the kqueue EVFILT_READ test. */
    let mut pipefd: [i32; 2] = [-1, -1];
    let pr = linux_syscall3(22, pipefd.as_mut_ptr() as usize, 0, 0);
    line_linux(|o| {
        o.s(b"[linux] pipe() -> ");
        o.i64(pr as i64);
        o.s(b" fds=");
        o.i64(pipefd[0] as i64);
        o.s(b",");
        o.i64(pipefd[1] as i64);
    });

    let old = linux_personality(EMBERKEN_PERSONALITY_MACOS);
    line(|o| {
        o.s(b"[linux] personality(0x10000000) old=");
        o.hex(old as u64);
        o.s(b" (PER_LINUX low byte=");
        o.hex((old as u64) & 0xff);
        o.s(b")");
    });

    /* Darwin BSD syscall 4 = write, 20 = getpid. */
    let wmsg = b"[macos] BSD write syscall 4 works (CF clear)\n";
    let (wr, wcf) = darwin_syscall(BSD_WRITE, 1, wmsg.as_ptr() as usize, wmsg.len(), 0, 0, 0);
    line(|o| {
        o.s(b"[macos] BSD write=");
        o.i64(wr as i64);
        o.s(b" carry=");
        o.u64(wcf as u64);
    });
    if wcf || wr as usize != wmsg.len() {
        ok = false;
    }
    let (pid, pcf) = darwin_syscall(BSD_GETPID, 0, 0, 0, 0, 0, 0);
    line(|o| {
        o.s(b"[macos] BSD getpid=");
        o.i64(pid as i64);
        o.s(b" carry=");
        o.u64(pcf as u64);
    });
    if pcf || pid <= 0 {
        ok = false;
    }

    /* Real Darwin error path: syscall 0 (nosys) must set CF + errno. */
    let (nr, ncf) = darwin_syscall(0, 0, 0, 0, 0, 0, 0);
    line(|o| {
        o.s(b"[macos] BSD nosys -> rax(errno)=");
        o.i64(nr as i64);
        o.s(b" carry=");
        o.u64(ncf as u64);
    });
    if !ncf || nr <= 0 {
        ok = false;
    }

    /* Mach task/thread/host self ports and port allocation. */
    let task_port = mach_trap(MACH_TASK_SELF, 0, 0, 0, 0, 0, 0);
    let reply_port = mach_trap(MACH_REPLY_PORT, 0, 0, 0, 0, 0, 0);
    line(|o| {
        o.s(b"[mach] task_self_trap=");
        o.hex(task_port as u64);
        o.s(b" mach_reply_port=");
        o.hex(reply_port as u64);
    });
    if task_port <= 0 || reply_port <= 0 {
        ok = false;
    }

    let mut port: u32 = 0;
    let kr = mach_trap(
        MACH_PORT_ALLOCATE,
        task_port as usize,
        MACH_PORT_RIGHT_RECEIVE,
        &mut port as *mut u32 as usize,
        0,
        0,
        0,
    );
    line(|o| {
        o.s(b"[mach] mach_port_allocate(RECEIVE) kr=");
        o.i64(kr as i64);
        o.s(b" name=");
        o.hex(port as u64);
    });
    if kr != KERN_SUCCESS || port == 0 {
        ok = false;
    }

    let kr = mach_trap(
        MACH_PORT_INSERT_RIGHT,
        task_port as usize,
        port as usize,
        port as usize,
        MACH_MSG_TYPE_MAKE_SEND,
        0,
        0,
    );
    line(|o| {
        o.s(b"[mach] mach_port_insert_right(MAKE_SEND) kr=");
        o.i64(kr as i64);
    });
    if kr != KERN_SUCCESS {
        ok = false;
    }

    /* Send a real Mach message to the port, then receive it. */
    let msg = MachMsg {
        hdr: MachMsgHeader {
            bits: MACH_MSG_TYPE_COPY_SEND as u32,
            size: core::mem::size_of::<MachMsg>() as u32,
            remote_port: port,
            local_port: 0,
            voucher_port: 0,
            id: 0x1234,
        },
        payload: 0xdead_beef_cafe_f00d,
    };
    let send_kr = mach_trap(
        MACH_MSG_TRAP,
        &msg as *const MachMsg as usize,
        MACH_SEND_MSG,
        core::mem::size_of::<MachMsg>(),
        0,
        0,
        0,
    );
    line(|o| {
        o.s(b"[mach] mach_msg_trap(SEND) kr=");
        o.hex(send_kr as u64);
        o.s(b" size=");
        o.u64(core::mem::size_of::<MachMsg>() as u64);
        o.s(b" id=");
        o.hex(0x1234);
    });
    if send_kr != KERN_SUCCESS {
        ok = false;
    }

    let mut rcv: MachMsg = core::mem::zeroed();
    let rcv_kr = mach_trap(
        MACH_MSG_TRAP,
        &mut rcv as *mut MachMsg as usize,
        MACH_RCV_MSG,
        0,
        core::mem::size_of::<MachMsg>(),
        port as usize,
        0,
    );
    line(|o| {
        o.s(b"[mach] mach_msg_trap(RCV) kr=");
        o.hex(rcv_kr as u64);
        o.s(b" id=");
        o.hex(rcv.hdr.id as u32 as u64);
        o.s(b" payload=");
        o.hex(rcv.payload);
        o.s(b" local_port=");
        o.hex(rcv.hdr.local_port as u64);
    });
    if rcv_kr != KERN_SUCCESS
        || rcv.hdr.id != 0x1234
        || rcv.payload != 0xdead_beef_cafe_f00d
        || rcv.hdr.local_port != port
    {
        ok = false;
    }

    /* Mach VM: vm_allocate, touch the memory, vm_deallocate. */
    let mut addr: u64 = 0;
    let kr = mach_trap(
        MACH_VM_ALLOCATE,
        task_port as usize,
        &mut addr as *mut u64 as usize,
        4096,
        VM_FLAGS_ANYWHERE,
        0,
        0,
    );
    line(|o| {
        o.s(b"[vm] mach_vm_allocate(4096) kr=");
        o.i64(kr as i64);
        o.s(b" addr=");
        o.hex(addr);
    });
    if kr != KERN_SUCCESS || addr == 0 {
        ok = false;
    } else {
        ptr::write_volatile(addr as *mut u64, 0x1122_3344_5566_7788);
        let v = ptr::read_volatile(addr as *const u64);
        line(|o| {
            o.s(b"[vm] read back=");
            o.hex(v);
        });
        if v != 0x1122_3344_5566_7788 {
            ok = false;
        }
        let dkr = mach_trap(
            MACH_VM_DEALLOCATE,
            task_port as usize,
            addr as usize,
            4096,
            0,
            0,
            0,
        );
        line(|o| {
            o.s(b"[vm] mach_vm_deallocate kr=");
            o.i64(dkr as i64);
        });
        if dkr != KERN_SUCCESS {
            ok = false;
        }
    }

    /* Mach VM: vm_map with explicit protections. */
    let mut addr2: u64 = 0;
    let kr = mach_trap(
        MACH_VM_MAP,
        task_port as usize,
        &mut addr2 as *mut u64 as usize,
        8192,
        0,
        VM_FLAGS_ANYWHERE,
        VM_PROT_READ | VM_PROT_WRITE,
    );
    line(|o| {
        o.s(b"[vm] mach_vm_map(8192, RW) kr=");
        o.i64(kr as i64);
        o.s(b" addr=");
        o.hex(addr2);
    });
    if kr != KERN_SUCCESS || addr2 == 0 {
        ok = false;
    } else {
        ptr::write_volatile(addr2 as *mut u32, 0xa5a5_5a5a);
        let v = ptr::read_volatile(addr2 as *const u32);
        line(|o| {
            o.s(b"[vm] map read back=");
            o.hex(v as u64);
        });
        if v != 0xa5a5_5a5a {
            ok = false;
        }
        let dkr = mach_trap(
            MACH_VM_DEALLOCATE,
            task_port as usize,
            addr2 as usize,
            8192,
            0,
            0,
            0,
        );
        if dkr != KERN_SUCCESS {
            ok = false;
        }
    }

    /* a not-ready-but-known Mach trap must return a real Mach error code */
    let nr_kr = mach_trap(
        MACH_VM_PROTECT,
        task_port as usize,
        0,
        4096,
        0,
        VM_PROT_READ,
        0,
    );
    line(|o| {
        o.s(b"[mach] mach_vm_protect (not ready) kr=");
        o.i64(nr_kr as i64);
        o.s(b" (KERN_NOT_SUPPORTED=46)");
    });
    if nr_kr != 46 {
        ok = false;
    }

    /* kqueue: create kq, watch pipe read end with EVFILT_READ. */
    let (kq, kcf) = darwin_syscall(BSD_KQUEUE, 0, 0, 0, 0, 0, 0);
    line(|o| {
        o.s(b"[kqueue] kqueue() fd=");
        o.i64(kq as i64);
        o.s(b" carry=");
        o.u64(kcf as u64);
    });
    if kcf || kq < 0 {
        ok = false;
    }

    let timeout = Timespec { tv_sec: 1, tv_nsec: 0 };
    let chg = Kevent {
        ident: pipefd[0] as u64,
        filter: EVFILT_READ,
        flags: EV_ADD,
        fflags: 0,
        data: 0,
        udata: 0xaaaa,
    };
    let mut out: Kevent = core::mem::zeroed();
    let pw = write_buf(pipefd[1] as usize, b"k");
    let (n, cf) = darwin_syscall(
        BSD_KEVENT,
        kq as usize,
        &chg as *const Kevent as usize,
        1,
        &mut out as *mut Kevent as usize,
        1,
        &timeout as *const Timespec as usize,
    );
    line(|o| {
        o.s(b"[kqueue] pipe write=");
        o.i64(pw as i64);
        o.s(b" kevent(READ) n=");
        o.i64(n as i64);
        o.s(b" carry=");
        o.u64(cf as u64);
        o.s(b" filter=");
        o.i64(out.filter as i64);
        o.s(b" ident=");
        o.i64(out.ident as i64);
        o.s(b" flags=");
        o.hex(out.flags as u64);
        o.s(b" udata=");
        o.hex(out.udata);
    });
    if cf || n != 1 || out.filter != EVFILT_READ || out.ident != pipefd[0] as u64
        || out.udata != 0xaaaa
    {
        ok = false;
    }

    /* Drain the pipe so the READ knote is no longer ready, and read it with
     * Darwin syscall 3 (read) to prove that path too. */
    let mut byte: u8 = 0;
    let (rd, rcf) = darwin_syscall(
        BSD_READ,
        pipefd[0] as usize,
        &mut byte as *mut u8 as usize,
        1,
        0,
        0,
        0,
    );
    line(|o| {
        o.s(b"[macos] BSD read=");
        o.i64(rd as i64);
        o.s(b" byte=");
        o.u64(byte as u64);
        o.s(b" carry=");
        o.u64(rcf as u64);
    });
    if rcf || rd != 1 || byte != b'k' {
        ok = false;
    }

    /* EVFILT_TIMER: 20 ms one-shot-ish clear timer, wait with 1s timeout. */
    let tchg = Kevent {
        ident: 7,
        filter: EVFILT_TIMER,
        flags: EV_ADD | EV_CLEAR,
        fflags: NOTE_USECONDS,
        data: 20_000,
        udata: 0xbbbb,
    };
    let mut tout: Kevent = core::mem::zeroed();
    let (n, cf) = darwin_syscall(
        BSD_KEVENT,
        kq as usize,
        &tchg as *const Kevent as usize,
        1,
        &mut tout as *mut Kevent as usize,
        1,
        &timeout as *const Timespec as usize,
    );
    line(|o| {
        o.s(b"[kqueue] kevent(TIMER 20ms) n=");
        o.i64(n as i64);
        o.s(b" carry=");
        o.u64(cf as u64);
        o.s(b" filter=");
        o.i64(tout.filter as i64);
        o.s(b" udata=");
        o.hex(tout.udata);
    });
    if cf || n != 1 || tout.filter != EVFILT_TIMER || tout.udata != 0xbbbb {
        ok = false;
    }

    /* EVFILT_USER: add, trigger, receive. */
    let uchg = Kevent {
        ident: 9,
        filter: EVFILT_USER,
        flags: EV_ADD | EV_CLEAR,
        fflags: 0,
        data: 0,
        udata: 0xcccc,
    };
    let (n, cf) = darwin_syscall(
        BSD_KEVENT,
        kq as usize,
        &uchg as *const Kevent as usize,
        1,
        0,
        0,
        0,
    );
    let trig = Kevent {
        ident: 9,
        filter: EVFILT_USER,
        flags: 0,
        fflags: NOTE_TRIGGER,
        data: 0,
        udata: 0xcccc,
    };
    let mut uout: Kevent = core::mem::zeroed();
    let (n2, cf2) = darwin_syscall(
        BSD_KEVENT,
        kq as usize,
        &trig as *const Kevent as usize,
        1,
        &mut uout as *mut Kevent as usize,
        1,
        &timeout as *const Timespec as usize,
    );
    line(|o| {
        o.s(b"[kqueue] kevent(USER add) n=");
        o.i64(n as i64);
        o.s(b" carry=");
        o.u64(cf as u64);
        o.s(b" trigger n=");
        o.i64(n2 as i64);
        o.s(b" filter=");
        o.i64(uout.filter as i64);
        o.s(b" udata=");
        o.hex(uout.udata);
    });
    if cf || n != 0 || cf2 || n2 != 1 || uout.filter != EVFILT_USER
        || uout.udata != 0xcccc
    {
        ok = false;
    }

    /* Deallocate the Mach port's send right. */
    let dkr = mach_trap(
        MACH_PORT_DEALLOCATE,
        task_port as usize,
        port as usize,
        0,
        0,
        0,
        0,
    );
    line(|o| {
        o.s(b"[mach] mach_port_deallocate kr=");
        o.i64(dkr as i64);
    });
    if dkr != KERN_SUCCESS {
        ok = false;
    }

    line(|o| {
        o.s(b"[test] RESULT: ");
        o.s(if ok { b"PASS" } else { b"FAIL" });
    });

    darwin_syscall(BSD_EXIT, if ok { 0 } else { 1 }, 0, 0, 0, 0, 0);
    loop {}
}
