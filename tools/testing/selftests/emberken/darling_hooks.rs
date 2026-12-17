// SPDX-License-Identifier: GPL-2.0
//
// EmberKen Darling kernel hooks test program (userspace, Rust only).
//
// Exercises the ioctl(2) interface on /dev/emberken_darling:
//   - personality is off by default; CLAIM/QUERY/RELEASE work
//   - NOTIFY delivers real fork and exit events through an eventfd
//   - THREAD_STATE snapshots a stopped Darling child and rejects a
//     non-Darling task after RELEASE
//
// Build for a static initramfs:
//   rustc -O --target x86_64-unknown-linux-musl \
//         -C target-feature=+crt-static -o darling_hooks_test darling_hooks.rs
//
// Exit code 0 = all checks passed, 1 = a check failed.

use std::fs::File;
use std::mem::size_of;
use std::os::fd::AsRawFd;

const DEVICE: &str = "/dev/emberken_darling";
const IOC_MAGIC: u32 = 0xEC;

// Linux _IOC(dir, type, nr, size); dir: 1=write, 2=read, 3=read|write.
const fn ioc(dir: u32, nr: u32, size: u32) -> u32 {
    (dir << 30) | (size << 16) | (IOC_MAGIC << 8) | nr
}

const IOC_QUERY: u32 = ioc(2, 0x00, size_of::<u32>() as u32);
const IOC_CLAIM: u32 = ioc(0, 0x01, 0);
const IOC_RELEASE: u32 = ioc(0, 0x02, 0);
const IOC_NOTIFY: u32 = ioc(1, 0x03, size_of::<Notify>() as u32);
const IOC_THREAD_STATE: u32 = ioc(3, 0x04, size_of::<ThreadState>() as u32);

const FLAG_CLAIMED: u32 = 1;

const EVENT_FORK: u32 = 1;
const EVENT_EXEC: u32 = 2;
const EVENT_EXIT: u32 = 4;
const EVENT_ALL: u32 = EVENT_FORK | EVENT_EXEC | EVENT_EXIT;

const STATE_RUNNING: u32 = 1;
const STATE_STOPPED: u32 = 2;
const STATE_TRACED: u32 = 4;

const REGS_MAX: usize = 64;

const SYS_IOCTL: i64 = 16; // x86_64
const SYS_EVENTFD2: i64 = 290; // x86_64
const SIGSTOP: i32 = 19;
const SIGCONT: i32 = 18;
const WUNTRACED: i32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct Notify {
    fd: u32,
    mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ThreadState {
    size: u32,
    tid: u32,
    state: u32,
    flags: u32,
    regs_size: u32,
    reserved: u32,
    regs: [u64; REGS_MAX],
}

impl Default for ThreadState {
    fn default() -> Self {
        ThreadState {
            size: size_of::<ThreadState>() as u32,
            tid: 0,
            state: 0,
            flags: 0,
            regs_size: 0,
            reserved: 0,
            regs: [0; REGS_MAX],
        }
    }
}

extern "C" {
    fn fork() -> i32;
    fn getpid() -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn read(fd: i32, buf: *mut core::ffi::c_void, count: usize) -> isize;
    fn close(fd: i32) -> i32;
    fn _exit(code: i32) -> !;
}

#[inline]
unsafe fn raw_syscall5(n: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize) -> i64 {
    let ret: i64;
    core::arch::asm!(
        "syscall",
        inlateout("rax") n as i64 => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        in("r10") a4,
        in("r8") a5,
        lateout("rcx") _,
        lateout("r11") _,
        options(nostack)
    );
    ret
}

fn darling(fd: i32, request: u32, arg: usize) -> i64 {
    // Raw syscall so negative kernel error codes are visible verbatim
    // instead of being turned into -1/errno by a libc wrapper.
    unsafe {
        raw_syscall5(
            SYS_IOCTL as usize,
            fd as usize,
            request as usize,
            arg,
            0,
            0,
        )
    }
}

fn check(ok: bool, what: &str) {
    if ok {
        println!("PASS: {}", what);
    } else {
        println!("FAIL: {}", what);
        std::process::exit(1);
    }
}

fn read_eventfd(fd: i32) -> u64 {
    let mut buf = 0u64;
    let n = unsafe {
        read(
            fd,
            &mut buf as *mut u64 as *mut core::ffi::c_void,
            size_of::<u64>(),
        )
    };
    if n != size_of::<u64>() as isize {
        println!("FAIL: eventfd read returned {}", n);
        std::process::exit(1);
    }
    buf
}

fn has_nonzero_regs(st: &ThreadState) -> bool {
    let words = (st.regs_size as usize) / size_of::<u64>();
    let words = words.min(REGS_MAX);
    st.regs[..words].iter().any(|&r| r != 0)
}

fn main() {
    println!("emberken-darling-test: start");

    let dev = match File::open(DEVICE) {
        Ok(f) => f,
        Err(e) => {
            println!("FAIL: open {}: {}", DEVICE, e);
            std::process::exit(1);
        }
    };
    let dfd = dev.as_raw_fd();
    println!("opened {}", DEVICE);

    let mut flags: u32 = 0xffff_ffff;
    let r = darling(dfd, IOC_QUERY, &mut flags as *mut u32 as usize);
    println!("query before claim: ret={} flags=0x{:x}", r, flags);
    check(r == 0 && flags == 0, "Darling personality is off by default");

    let r = darling(dfd, IOC_CLAIM, 0);
    check(r == 0, "claim Darling personality");
    let mut flags: u32 = 0;
    let r = darling(dfd, IOC_QUERY, &mut flags as *mut u32 as usize);
    println!("query after claim: ret={} flags=0x{:x}", r, flags);
    check(r == 0 && flags == FLAG_CLAIMED, "claim sets the Darling flag");

    let efd = unsafe { raw_syscall5(SYS_EVENTFD2 as usize, 0, 0, 0, 0, 0) };
    check(efd >= 0, "eventfd created");
    let efd = efd as i32;
    let mut notify = Notify {
        fd: efd as u32,
        mask: EVENT_ALL,
    };
    let nret = darling(
        dfd,
        IOC_NOTIFY,
        &mut notify as *mut Notify as usize,
    );
    check(nret == 0, "register fork/exec/exit notification eventfd");

    let mut self_st = ThreadState::default();
    let sret = darling(
        dfd,
        IOC_THREAD_STATE,
        &mut self_st as *mut ThreadState as usize,
    );
    println!(
        "self thread state: ret={} tid={} state=0x{:x} flags=0x{:x} regs_size={}",
        sret, self_st.tid, self_st.state, self_st.flags, self_st.regs_size
    );
    check(sret == 0, "read self thread state");
    check(
        (self_st.state & STATE_RUNNING) != 0,
        "self thread state reports running",
    );
    check(
        (self_st.flags & FLAG_CLAIMED) != 0,
        "thread state reports Darling flag",
    );
    check(
        self_st.regs_size > 0 && has_nonzero_regs(&self_st),
        "self thread state contains real register values",
    );

    let child = unsafe { fork() };
    if child < 0 {
        println!("FAIL: fork returned {}", child);
        std::process::exit(1);
    }
    if child == 0 {
        // Child inherits the Darling claim and the notification eventfd.
        unsafe {
            kill(getpid(), SIGSTOP);
            _exit(0);
        }
    }
    println!("PASS: fork");

    let mut status = 0i32;
    let w = unsafe { waitpid(child, &mut status, WUNTRACED) };
    check(w == child && (status & 0xff) == 0x7f, "child stopped with SIGSTOP");

    let fork_ev = read_eventfd(efd);
    println!("eventfd after fork (mask=0x{}): {}", EVENT_ALL, fork_ev);
    check(fork_ev >= 1, "fork event delivered through eventfd");

    let mut child_st = ThreadState::default();
    child_st.tid = child as u32;
    let cret = darling(
        dfd,
        IOC_THREAD_STATE,
        &mut child_st as *mut ThreadState as usize,
    );
    println!(
        "child thread state: ret={} tid={} state=0x{:x} flags=0x{:x} regs_size={}",
        cret, child_st.tid, child_st.state, child_st.flags, child_st.regs_size
    );
    check(cret == 0, "read stopped child thread state");
    check(
        (child_st.state & STATE_STOPPED) != 0 && (child_st.state & STATE_TRACED) == 0,
        "stopped child reported as stopped",
    );
    check(
        (child_st.flags & FLAG_CLAIMED) != 0,
        "child inherited the Darling claim",
    );
    check(
        child_st.regs_size > 0 && has_nonzero_regs(&child_st),
        "child thread state contains real register values",
    );

    check(unsafe { kill(child, SIGCONT) } == 0, "resume child");
    let mut exit_status = 0i32;
    let w2 = unsafe { waitpid(child, &mut exit_status, 0) };
    check(w2 == child, "wait for child exit");
    check(
        (exit_status & 0x7f) == 0 && ((exit_status >> 8) & 0xff) == 0,
        "child exited with code 0",
    );

    let exit_ev = read_eventfd(efd);
    println!("eventfd after child exit: {}", exit_ev);
    check(exit_ev >= 1, "exit event delivered through eventfd");

    check(darling(dfd, IOC_RELEASE, 0) == 0, "release Darling personality");
    let mut flags: u32 = 0xffff_ffff;
    let r = darling(dfd, IOC_QUERY, &mut flags as *mut u32 as usize);
    println!("query after release: ret={} flags=0x{:x}", r, flags);
    check(r == 0 && flags == 0, "release clears the Darling flag");

    let mut after_st = ThreadState::default();
    let aret = darling(
        dfd,
        IOC_THREAD_STATE,
        &mut after_st as *mut ThreadState as usize,
    );
    println!("thread state after release: ret={}", aret);
    check(aret == -13, "thread state refuses a non-Darling task (EACCES)");

    check(unsafe { close(efd) } == 0, "close eventfd");
    drop(dev);
    println!("emberken-darling-test: PASS");
}
