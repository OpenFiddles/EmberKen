// SPDX-License-Identifier: GPL-2.0
//
// EmberKen native Windows NT kernel layer: per-process handle/object table,
// NT file, synchronization, section, process/thread creation and exception
// basics.  Native Linux behavior is unchanged unless a process selects the
// NT personality (selected through the EmberKen personality syscall 463,
// EMBER_PERSONALITY_NT; the common x86-64 entry path calls
// ember_nt_ext_syscall here first and falls back to rust/kernel/ember/nt.rs
// for the services owned by that first-step layer).

mod dispatch;
mod file;
mod ntdef;
mod object;

use kernel::bindings;
use kernel::prelude::*;

use ntdef::*;

/// Spare personality bit meaning "NT syscall table" (EMBER_PERSONALITY_NT_BIT
/// in include/linux/ember_personality.h, shared with rust/kernel/ember/).
/// Bit 28 is the macOS personality, so NT uses bit 29.
pub const EMBER_NT_PERSONALITY_BIT: u32 = 0x2000_0000;

/// Sentinel returned from ember_nt_ext_syscall when the original
/// rust/kernel/ember/nt.rs implementation owns the call.
const UNHANDLED: i64 = i64::MIN;

extern "C" {
    fn ember_nt_glue_init() -> i32;
}

struct EmberNt;

impl kernel::Module for EmberNt {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        object::init();
        let glue_ret = unsafe { ember_nt_glue_init() };
        if glue_ret != 0 {
            return Err(kernel::error::Error::from_errno(glue_ret));
        }
        pr_info!(
            "ember-nt: Windows NT kernel layer ready (handles, files, sync, sections, threads, exceptions)\n"
        );
        Ok(EmberNt)
    }
}

module! {
    type: EmberNt,
    name: "ember_nt",
    author: "OpenFiddles",
    description: "EmberKen Windows NT kernel layer",
    license: "GPL",
}

#[inline]
fn active() -> bool {
    unsafe { ((*object::current_task_raw()).personality & EMBER_NT_PERSONALITY_BIT) != 0 }
}

fn arg_count(nr: u32) -> usize {
    match nr {
        NT_CREATE_FILE | NT_CREATE_THREAD_EX | NT_CREATE_THREAD => 11,
        NT_MAP_VIEW_OF_SECTION => 10,
        NT_READ_FILE | NT_WRITE_FILE => 9,
        NT_CREATE_PROCESS_EX | NT_CREATE_PROCESS => 8,
        NT_DUPLICATE_OBJECT | NT_CREATE_SECTION => 7,
        NT_OPEN_FILE | NT_ALLOCATE_VIRTUAL_MEMORY => 6,
        NT_WAIT_FOR_MULTIPLE_OBJECTS | NT_FREE_VIRTUAL_MEMORY | NT_READ_VIRTUAL_MEMORY
        | NT_WRITE_VIRTUAL_MEMORY | NT_DELAY_EXECUTION | NT_QUERY_SECTION
        | NT_QUERY_INFORMATION_PROCESS | NT_QUERY_INFORMATION_THREAD
        | NT_CREATE_EVENT | NT_CREATE_SEMAPHORE => 5,
        _ => 4,
    }
}

/// Extended NT syscall entry called first from arch/x86/entry/common.c.
/// Returns UNHANDLED for the calls owned by the first-step NT layer in
/// rust/kernel/ember/nt.rs (legacy console NtWriteFile handles 0x8/0xC,
/// NtAllocateVirtualMemory, NtFreeVirtualMemory, NtTerminateProcess, and
/// NtQueryInformationProcess, which that layer's test expects to report
/// STATUS_NOT_IMPLEMENTED) and for out-of-range service numbers, so existing
/// behavior is unchanged.
#[unsafe(no_mangle)]
pub extern "C" fn ember_nt_ext_syscall(regs: *const bindings::pt_regs, nr: u32) -> i64 {
    if !active() || regs.is_null() {
        return UNHANDLED;
    }
    let r = unsafe { &*regs };
    // Keep the first-step layer's semantics for its own services.
    if nr == NT_WRITE_FILE {
        let h = r.r10 as u64;
        if h == 8 || h == 12 {
            return UNHANDLED;
        }
    }
    if nr == NT_ALLOCATE_VIRTUAL_MEMORY
        || nr == NT_FREE_VIRTUAL_MEMORY
        || nr == NT_TERMINATE_PROCESS
        || nr == NT_QUERY_INFORMATION_PROCESS
    {
        return UNHANDLED;
    }
    if nr >= 0x1000 {
        return UNHANDLED;
    }
    let mut args = [0u64; 12];
    args[0] = r.r10 as u64;
    args[1] = r.dx as u64;
    args[2] = r.r8 as u64;
    args[3] = r.r9 as u64;
    let count = arg_count(nr).max(4);
    if count > 4 {
        let sp = r.sp as usize;
        for i in 4..count {
            let slot = sp.wrapping_add(0x28 + (i - 4) * 8) as u64;
            match unsafe { read_u64_user(slot) } {
                Some(v) => args[i] = v,
                None => {
                    return STATUS_ACCESS_VIOLATION as i64;
                }
            }
        }
    }
    dispatch::dispatch(nr, &args, regs as *mut bindings::pt_regs) as i64
}

/// Called from the kprobe on force_sig_fault() in ember/ember_nt_glue.c when
/// a user fault happens.  For NT personality processes it prints a clean
/// Windows-style exception report; the normal Linux fatal signal then
/// terminates the process.
#[unsafe(no_mangle)]
pub extern "C" fn ember_nt_fault_report(sig: i32, code: i32, addr: u64) {
    dispatch::fault_report(sig, code, addr);
}

/// Called from the sched_process_exit tracepoint work item in
/// ember/ember_nt_glue.c.
#[unsafe(no_mangle)]
pub extern "C" fn ember_nt_on_task_exit(tgid: i32, tid: i32) {
    // Runs in a workqueue context, so do not check the current task's
    // personality: it is the exiting NT task (tgid/tid) that owns handles.
    object::mark_dead(tgid, tid);
    if tgid == tid {
        object::process_cleanup(tgid);
    }
}
