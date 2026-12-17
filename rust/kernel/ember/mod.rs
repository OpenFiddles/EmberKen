// SPDX-License-Identifier: GPL-2.0
//! EmberKen syscall personality layer.
//!
//! A task's syscall personality selects which syscall table the x86-64
//! syscall entry path uses. The default is [`LINUX`], so normal Linux tasks
//! behave exactly as before.
//!
//! A task selects a personality with x86-64 syscall [`EMBER_SYSCALL_PERSONALITY`]
//! (number 463):
//!
//! ```text
//! syscall(463, EMBER_PERSONALITY_NT);
//! ```
//!
//! The switch applies immediately when the syscall returns to user mode, so
//! the caller (a loader) does its Linux work first, makes this its last
//! Linux syscall, and then jumps straight to the target entry point. The
//! personality is per task, inherited by `fork()`/`clone()` (the whole
//! `task_struct` is copied), and stored in one spare high bit of
//! `task_struct::personality` (`EMBER_PERSONALITY_NT_BIT`), so no
//! `task_struct` layout change is needed.
//!
//! See `docs/syscall-personality.md`.

use crate::bindings;
use crate::ffi::{c_long, c_ulong};

// The NT syscall table reads x86-64 pt_regs fields and CONFIG_EMBER_NT
// depends on X86_64; only build it there. The personality switch below
// is architecture-independent.
#[cfg(target_arch = "x86_64")]
mod nt;

/// Native Linux syscall table (the default).
pub const LINUX: u8 = 0;
/// Windows/NT x64 syscall table.
pub const NT: u8 = 1;

/// x86-64 syscall number, matching `EMBER_SYSCALL_PERSONALITY` in uapi.
pub const EMBER_SYSCALL_PERSONALITY: c_ulong = 463;

/// Spare bit in `task_struct::personality` that means "NT syscall table".
/// Upstream uses bits 0-27 for Linux personality flags; bit 28 is the
/// macOS personality (EMBERKEN_PERSONALITY_MACOS).
pub const NT_BIT: c_ulong = 0x2000_0000;

const EINVAL: c_long = 22;

/// Handle `syscall(EMBER_SYSCALL_PERSONALITY, personality)`.
///
/// Called from the C syscall glue (`kernel/ember_personality.c`) with the
/// current task pointer.
#[no_mangle]
pub extern "C" fn ember_set_syscall_personality(
    task: *mut bindings::task_struct,
    personality: c_ulong,
) -> c_long {
    if task.is_null() {
        return -EINVAL;
    }

    // SAFETY: `task` is the current task, passed by the syscall path while
    // running in that task's context, so it cannot go away meanwhile.
    let task = unsafe { &mut *task };

    let bit = NT_BIT as u32;
    match personality {
        p if p == LINUX as c_ulong => task.personality &= !bit,
        p if p == NT as c_ulong => task.personality |= bit,
        _ => return -EINVAL,
    }

    0
}
