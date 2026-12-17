// SPDX-License-Identifier: GPL-2.0
//
// NT system call dispatch for the EmberKen Windows NT kernel layer.

use core::mem::size_of;
use core::ptr;
use core::sync::atomic::Ordering;

use kernel::bindings;
use kernel::ffi::{c_char, c_void};
use kernel::prelude::*;
use kernel::sync::Arc;

use crate::file;
use crate::ntdef::*;
use crate::object::*;

const CLONE_VM: u64 = 0x0000_0100;
const CLONE_FS: u64 = 0x0000_0200;
const CLONE_FILES: u64 = 0x0000_0400;
const CLONE_SIGHAND: u64 = 0x0000_0800;
const CLONE_THREAD: u64 = 0x0001_0000;
const CLONE_SYSVSEM: u64 = 0x0004_0000;
const CLONE_UNTRACED: u64 = 0x0080_0000;

const PROT_NONE: u64 = 0;
const PROT_READ: u64 = 1;
const PROT_WRITE: u64 = 2;
const PROT_EXEC: u64 = 4;
const MAP_SHARED: u64 = 0x01;
const MAP_PRIVATE: u64 = 0x02;
const MAP_FIXED: u64 = 0x10;
const MAP_ANONYMOUS: u64 = 0x20;

const SIGCHLD: i32 = 17;
const SIGSEGV: i32 = 11;

extern "C" {
    fn shmem_file_setup(name: *const c_char, size: i64, flags: u64) -> *mut bindings::file;
}

fn ok() -> u64 {
    STATUS_SUCCESS as u64
}

fn err(s: u32) -> u64 {
    s as u64
}

fn neg_errno(p: i64) -> Option<u32> {
    if p < 0 && p >= -4095 {
        Some(match -p {
            1 | 13 | 30 => STATUS_ACCESS_DENIED,
            2 | 20 => STATUS_OBJECT_NAME_NOT_FOUND,
            12 => STATUS_NO_MEMORY,
            17 => STATUS_OBJECT_NAME_COLLISION,
            22 => STATUS_INVALID_PARAMETER,
            36 => STATUS_OBJECT_PATH_NOT_FOUND,
            _ => STATUS_NOT_SUPPORTED,
        })
    } else {
        None
    }
}

unsafe fn task_pt_regs(task: *mut bindings::task_struct) -> *mut bindings::pt_regs {
    let stack = unsafe { (*task).stack as usize };
    let top = stack + (4096usize << bindings::THREAD_SIZE_ORDER);
    (top - size_of::<bindings::pt_regs>()) as *mut bindings::pt_regs
}

// ---------------------------------------------------------------------------
// Handle helpers
// ---------------------------------------------------------------------------
fn lookup_file(tgid: i32, h: u64) -> Result<Arc<FileObject>, u32> {
    match lookup_handle(tgid, h)? {
        o => match &*o {
            Object::File(f) => Ok(f.clone()),
            _ => Err(STATUS_INVALID_HANDLE),
        },
    }
}

fn process_handle_pid(tgid: i32, h: u64) -> Result<i32, u32> {
    if h == CURRENT_PROCESS_HANDLE {
        return Ok(current_tgid());
    }
    let o = lookup_handle(tgid, h)?;
    match &*o {
        Object::Process(p) => Ok(p.pid),
        _ => Err(STATUS_INVALID_HANDLE),
    }
}

fn thread_handle_info(tgid: i32, h: u64) -> Result<(i32, Option<u64>), u32> {
    if h == CURRENT_THREAD_HANDLE {
        return Ok((current_tid(), None));
    }
    let o = lookup_handle(tgid, h)?;
    match &*o {
        Object::Thread(t) => Ok((
            t.tid,
            Some(t.start_address.load(Ordering::SeqCst)),
        )),
        _ => Err(STATUS_INVALID_HANDLE),
    }
}

fn read_timeout(ptr: u64) -> Result<Option<i64>, u32> {
    if ptr == 0 {
        return Ok(None);
    }
    match unsafe { read_user::<i64>(ptr) } {
        Some(v) => Ok(Some(v)),
        None => Err(STATUS_ACCESS_VIOLATION),
    }
}

fn nt_protect_to_linux(prot: u32) -> Option<u64> {
    match prot {
        PAGE_NOACCESS => Some(PROT_NONE),
        PAGE_READONLY | PAGE_EXECUTE => Some(PROT_READ | if prot == PAGE_EXECUTE { PROT_EXEC } else { 0 }),
        PAGE_READWRITE | PAGE_WRITECOPY => Some(PROT_READ | PROT_WRITE),
        PAGE_EXECUTE_READ => Some(PROT_READ | PROT_EXEC),
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => {
            Some(PROT_READ | PROT_WRITE | PROT_EXEC)
        }
        _ => None,
    }
}

fn linux_protect_to_nt(prot: u32) -> u32 {
    match prot {
        PAGE_NOACCESS => 0,
        PAGE_READONLY => PROT_READ as u32,
        PAGE_READWRITE | PAGE_WRITECOPY => PROT_READ as u32 | PROT_WRITE as u32,
        PAGE_EXECUTE => PROT_EXEC as u32,
        PAGE_EXECUTE_READ => PROT_READ as u32 | PROT_EXEC as u32,
        PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY => {
            PROT_READ as u32 | PROT_WRITE as u32 | PROT_EXEC as u32
        }
        _ => 3,
    }
}

// ---------------------------------------------------------------------------
// File calls
// ---------------------------------------------------------------------------
fn nt_create_or_open_file(args: &[u64; 12], open_only: bool) -> u64 {
    let tgid = current_tgid();
    let out_handle_ptr = args[0];
    let desired_access = args[1] as u32;
    let oa_ptr = args[2];
    let iosb = args[3];
    let share_access;
    let disposition;
    let create_options;
    if open_only {
        share_access = args[4] as u32;
        disposition = FILE_OPEN;
        create_options = args[5] as u32;
    } else {
        share_access = args[6] as u32;
        disposition = args[7] as u32;
        create_options = args[8] as u32;
    }
    let name = match unsafe { file::read_object_name(oa_ptr) } {
        Ok(Some(n)) => n,
        Ok(None) => return err(STATUS_INVALID_PARAMETER),
        Err(e) => return err(e),
    };
    let (fobj, info) = match file::open_file(
        name.as_slice(),
        desired_access,
        disposition,
        create_options,
        share_access,
    ) {
        Ok(v) => v,
        Err(e) => {
            let _ = unsafe { write_io_status(iosb, e, 0) };
            return err(e);
        }
    };
    let obj = match Arc::new(Object::File(fobj), GF) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    let h = match alloc_handle(tgid, obj) {
        Ok(h) => h,
        Err(e) => return err(e),
    };
    if !unsafe { write_u64_user(out_handle_ptr, h) } {
        let _ = close_handle(tgid, h);
        return err(STATUS_ACCESS_VIOLATION);
    }
    let _ = unsafe { write_io_status(iosb, STATUS_SUCCESS, info) };
    ok()
}

fn nt_read_or_write_file(args: &[u64; 12], is_write: bool) -> u64 {
    let tgid = current_tgid();
    let fobj = match lookup_file(tgid, args[0]) {
        Ok(f) => f,
        Err(e) => return err(e),
    };
    // Validate the optional completion event handle if given.
    let event_handle = args[1];
    let mut event_obj: Option<Arc<Object>> = None;
    if event_handle != 0 && event_handle != CURRENT_PROCESS_HANDLE && event_handle != CURRENT_THREAD_HANDLE {
        match lookup_handle(tgid, event_handle) {
            Ok(o) => {
                if !matches!(&*o, Object::Event(_)) {
                    return err(STATUS_INVALID_HANDLE);
                }
                event_obj = Some(o);
            }
            Err(e) => return err(e),
        }
    }
    let iosb = args[4];
    let user_buf = args[5];
    let length = args[6] as u32;
    let raw_offset = match read_timeout(args[7]) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    let res = if is_write {
        file::write_file(&fobj, raw_offset, user_buf, length)
    } else {
        file::read_file(&fobj, raw_offset, user_buf, length)
    };
    let (status, info) = match res {
        Ok((n, _i)) => (STATUS_SUCCESS, n as u64),
        Err(e) => (e, 0),
    };
    let _ = unsafe { write_io_status(iosb, status, info) };
    if let Some(ev) = event_obj {
        if let Object::Event(e) = &*ev {
            e.signaled.store(true, Ordering::SeqCst);
            wake_all();
        }
    }
    if status == STATUS_SUCCESS {
        ok()
    } else {
        err(status)
    }
}

fn nt_query_information_file(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let fobj = match lookup_file(tgid, args[0]) {
        Ok(f) => f,
        Err(e) => return err(e),
    };
    let iosb = args[1];
    let buf = args[2];
    let len = args[3] as u32 as usize;
    let class = args[4] as u32;
    match class {
        FILE_STANDARD_INFORMATION_CLASS => {
            if len < size_of::<FileStandardInformation>() {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let size = file::file_size(&fobj);
            let aligned = (size + 4095) & !4095;
            let info = FileStandardInformation {
                allocation_size: aligned as i64,
                end_of_file: size as i64,
                number_of_links: 1,
                delete_pending: 0,
                directory: if fobj.directory { 1 } else { 0 },
                _pad: [0; 2],
            };
            if !unsafe { write_user::<FileStandardInformation>(buf, &info) } {
                return err(STATUS_ACCESS_VIOLATION);
            }
            let _ = unsafe {
                write_io_status(iosb, STATUS_SUCCESS, size_of::<FileStandardInformation>() as u64)
            };
            ok()
        }
        FILE_POSITION_INFORMATION_CLASS => {
            if len < size_of::<FilePositionInformation>() {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let info = FilePositionInformation {
                current_byte_offset: fobj.offset.load(Ordering::SeqCst),
            };
            if !unsafe { write_user::<FilePositionInformation>(buf, &info) } {
                return err(STATUS_ACCESS_VIOLATION);
            }
            let _ = unsafe {
                write_io_status(iosb, STATUS_SUCCESS, size_of::<FilePositionInformation>() as u64)
            };
            ok()
        }
        _ => err(STATUS_INVALID_INFO_CLASS),
    }
}

fn nt_set_information_file(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let fobj = match lookup_file(tgid, args[0]) {
        Ok(f) => f,
        Err(e) => return err(e),
    };
    let iosb = args[1];
    let buf = args[2];
    let len = args[3] as u32 as usize;
    let class = args[4] as u32;
    match class {
        FILE_POSITION_INFORMATION_CLASS => {
            if len < 8 {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let v = match unsafe { read_user::<i64>(buf) } {
                Some(v) => v,
                None => return err(STATUS_ACCESS_VIOLATION),
            };
            if v < 0 {
                return err(STATUS_INVALID_PARAMETER);
            }
            fobj.offset.store(v, Ordering::SeqCst);
            let _ = unsafe { write_io_status(iosb, STATUS_SUCCESS, 8) };
            ok()
        }
        FILE_END_OF_FILE_INFORMATION_CLASS => {
            if len < 8 {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let v = match unsafe { read_user::<i64>(buf) } {
                Some(v) => v,
                None => return err(STATUS_ACCESS_VIOLATION),
            };
            if v < 0 {
                return err(STATUS_INVALID_PARAMETER);
            }
            match file::file_set_eof(&fobj, v) {
                Ok(()) => {
                    let _ = unsafe { write_io_status(iosb, STATUS_SUCCESS, 8) };
                    ok()
                }
                Err(e) => err(e),
            }
        }
        _ => err(STATUS_INVALID_INFO_CLASS),
    }
}

// ---------------------------------------------------------------------------
// Synchronization objects
// ---------------------------------------------------------------------------
fn create_named_or_anon(
    tgid: i32,
    name: Option<KVec<u8>>,
    obj: Arc<Object>,
    out_handle_ptr: u64,
) -> u64 {
    if let Some(raw_name) = name {
        let norm = normalize_object_name(raw_name.as_slice());
        if !norm.is_empty() {
            if let Err(e) = register_named(norm, obj.clone()) {
                return err(e);
            }
        }
    }
    let h = match alloc_handle(tgid, obj) {
        Ok(h) => h,
        Err(e) => return err(e),
    };
    if !unsafe { write_u64_user(out_handle_ptr, h) } {
        let _ = close_handle(tgid, h);
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn open_named_object(
    out_handle_ptr: u64,
    oa_ptr: u64,
    want: fn(&Object) -> bool,
) -> u64 {
    let tgid = current_tgid();
    let name = match unsafe { file::read_object_name(oa_ptr) } {
        Ok(Some(n)) => n,
        Ok(None) => return err(STATUS_INVALID_PARAMETER),
        Err(e) => return err(e),
    };
    let norm = normalize_object_name(name.as_slice());
    let obj = match lookup_named(norm.as_slice()) {
        Some(o) => o,
        None => return err(STATUS_OBJECT_NAME_NOT_FOUND),
    };
    if !want(&obj) {
        return err(STATUS_OBJECT_TYPE_MISMATCH);
    }
    let h = match alloc_handle(tgid, obj) {
        Ok(h) => h,
        Err(e) => return err(e),
    };
    if !unsafe { write_u64_user(out_handle_ptr, h) } {
        let _ = close_handle(tgid, h);
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

const STATUS_OBJECT_TYPE_MISMATCH: u32 = 0xc000_0024;

fn nt_create_event(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let name = match unsafe { file::read_object_name(args[2]) } {
        Ok(n) => n,
        Err(e) => return err(e),
    };
    let event_type = args[3] as u32;
    let manual = match event_type {
        EVENT_NOTIFICATION => true,
        EVENT_SYNCHRONIZATION => false,
        _ => return err(STATUS_INVALID_PARAMETER),
    };
    let initial = (args[4] as u8) != 0;
    let obj = match Arc::new(Object::Event(EventObject::new(manual, initial)), GF) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    create_named_or_anon(tgid, name, obj, args[0])
}

fn nt_open_event(args: &[u64; 12]) -> u64 {
    open_named_object(args[0], args[2], |o| matches!(o, Object::Event(_)))
}

fn nt_set_event(args: &[u64; 12], clear: bool) -> u64 {
    let tgid = current_tgid();
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let ev = match &*obj {
        Object::Event(e) => e,
        _ => return err(STATUS_INVALID_HANDLE),
    };
    let prev = if clear {
        ev.signaled.swap(false, Ordering::SeqCst)
    } else if ev.manual_reset {
        ev.signaled.swap(true, Ordering::SeqCst)
    } else {
        let p = ev.signaled.load(Ordering::SeqCst);
        ev.signaled.store(true, Ordering::SeqCst);
        p
    };
    if args[1] != 0 {
        if !unsafe { write_u32_user(args[1], if prev { 1 } else { 0 }) } {
            return err(STATUS_ACCESS_VIOLATION);
        }
    }
    if !clear {
        wake_all();
    }
    ok()
}

fn nt_create_mutant(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let name = match unsafe { file::read_object_name(args[2]) } {
        Ok(n) => n,
        Err(e) => return err(e),
    };
    let initial_owner = (args[3] as u8) != 0;
    let obj = match Arc::new(Object::Mutant(MutantObject::new(initial_owner)), GF) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    create_named_or_anon(tgid, name, obj, args[0])
}

fn nt_open_mutant(args: &[u64; 12]) -> u64 {
    open_named_object(args[0], args[2], |o| matches!(o, Object::Mutant(_)))
}

fn nt_release_mutant(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let m = match &*obj {
        Object::Mutant(m) => m,
        _ => return err(STATUS_INVALID_HANDLE),
    };
    match m.release(current_tid()) {
        Ok(prev) => {
            if args[1] != 0 {
                if !unsafe { write_u32_user(args[1], prev) } {
                    return err(STATUS_ACCESS_VIOLATION);
                }
            }
            ok()
        }
        Err(e) => err(e),
    }
}

fn nt_create_semaphore(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let name = match unsafe { file::read_object_name(args[2]) } {
        Ok(n) => n,
        Err(e) => return err(e),
    };
    let initial = args[3] as i32;
    let max = args[4] as i32;
    if max <= 0 || initial < 0 || initial > max {
        return err(STATUS_INVALID_PARAMETER);
    }
    let obj = match Arc::new(
        Object::Semaphore(SemaphoreObject {
            count: core::sync::atomic::AtomicI32::new(initial),
            max_count: max,
        }),
        GF,
    ) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    create_named_or_anon(tgid, name, obj, args[0])
}

fn nt_open_semaphore(args: &[u64; 12]) -> u64 {
    open_named_object(args[0], args[2], |o| matches!(o, Object::Semaphore(_)))
}

fn nt_release_semaphore(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let s = match &*obj {
        Object::Semaphore(s) => s,
        _ => return err(STATUS_INVALID_HANDLE),
    };
    match s.release(args[1] as i32) {
        Ok(prev) => {
            if args[2] != 0 {
                if !unsafe { write_u32_user(args[2], prev) } {
                    return err(STATUS_ACCESS_VIOLATION);
                }
            }
            ok()
        }
        Err(e) => err(e),
    }
}

fn nt_wait_for_single_object(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let alertable = (args[1] as u8) != 0;
    let timeout = match read_timeout(args[2]) {
        Ok(t) => t,
        Err(e) => return err(e),
    };
    // Only waitable object types are accepted.
    match &*obj {
        Object::Event(_) | Object::Mutant(_) | Object::Semaphore(_) | Object::Thread(_) | Object::Process(_) => {}
        _ => return err(STATUS_NOT_SUPPORTED),
    }
    loop {
        let outcome = wait_until(|| is_object_ready(&obj), timeout, alertable);
        match outcome {
            WaitOutcome::Timeout => return err(STATUS_TIMEOUT),
            WaitOutcome::Alerted => return err(STATUS_ALERTED),
            WaitOutcome::Object => {
                if let Some(st) = acquire_object(&obj) {
                    return st as u64;
                }
                // Another waiter won the race; poll again.
                if timeout == Some(0) {
                    return err(STATUS_TIMEOUT);
                }
            }
        }
    }
}

fn nt_wait_for_multiple_objects(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let count = args[0] as u32;
    if count == 0 || count > 64 {
        return err(STATUS_INVALID_PARAMETER);
    }
    let handles_ptr = args[1];
    let wait_all = args[2] != 0;
    let alertable = (args[3] as u8) != 0;
    let timeout = match read_timeout(args[4]) {
        Ok(t) => t,
        Err(e) => return err(e),
    };
    let mut objs: KVec<Arc<Object>> = match KVec::with_capacity(count as usize, GF) {
        Ok(v) => v,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    for i in 0..count as usize {
        let h = match unsafe { read_user::<u64>(handles_ptr + (i as u64) * 8) } {
            Some(v) => v,
            None => return err(STATUS_ACCESS_VIOLATION),
        };
        let o = match lookup_handle(tgid, h) {
            Ok(o) => o,
            Err(e) => return err(e),
        };
        match &*o {
            Object::Event(_) | Object::Mutant(_) | Object::Semaphore(_) | Object::Thread(_) | Object::Process(_) => {}
            _ => return err(STATUS_NOT_SUPPORTED),
        }
        if objs.push(o, GF).is_err() {
            return err(STATUS_NO_MEMORY);
        }
    }
    loop {
        let outcome = wait_until(
            || {
                if wait_all {
                    for o in objs.iter() {
                        if !is_object_ready(o) {
                            return false;
                        }
                    }
                    true
                } else {
                    for o in objs.iter() {
                        if is_object_ready(o) {
                            return true;
                        }
                    }
                    false
                }
            },
            timeout,
            alertable,
        );
        match outcome {
            WaitOutcome::Timeout => return err(STATUS_TIMEOUT),
            WaitOutcome::Alerted => return err(STATUS_ALERTED),
            WaitOutcome::Object => {
                if wait_all {
                    let mut all_ok = true;
                    let mut acquired: KVec<usize> = KVec::new();
                    for (i, o) in objs.iter().enumerate() {
                        if acquire_object(o).is_none() {
                            all_ok = false;
                            break;
                        }
                        let _ = acquired.push(i, GF);
                    }
                    if all_ok {
                        return STATUS_SUCCESS as u64;
                    }
                    if timeout == Some(0) {
                        return err(STATUS_TIMEOUT);
                    }
                } else {
                    for (i, o) in objs.iter().enumerate() {
                        if let Some(_) = acquire_object(o) {
                            return i as u64;
                        }
                    }
                    if timeout == Some(0) {
                        return err(STATUS_TIMEOUT);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sections and virtual memory
// ---------------------------------------------------------------------------
fn nt_create_section(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let name = match unsafe { file::read_object_name(args[2]) } {
        Ok(n) => n,
        Err(e) => return err(e),
    };
    let max_size: u64 = if args[3] != 0 {
        match unsafe { read_user::<i64>(args[3]) } {
            Some(v) if v > 0 => v as u64,
            Some(_) => return err(STATUS_INVALID_PARAMETER),
            None => return err(STATUS_ACCESS_VIOLATION),
        }
    } else {
        0
    };
    let protect = args[4] as u32;
    if nt_protect_to_linux(protect).is_none() {
        return err(STATUS_INVALID_PAGE_PROTECTION);
    }
    let attributes = args[5] as u32;
    if attributes & SEC_IMAGE != 0 {
        return err(STATUS_NOT_SUPPORTED);
    }
    let file_handle = args[6];
    let section = if file_handle != 0 {
        let fobj = match lookup_file(tgid, file_handle) {
            Ok(f) => f,
            Err(e) => return err(e),
        };
        let fsize = file::file_size(&fobj);
        let mut size = if max_size == 0 { fsize } else { max_size };
        if size < fsize {
            size = fsize;
        }
        size = (size + 4095) & !4095;
        if size == 0 {
            return err(STATUS_INVALID_VIEW_SIZE);
        }
        SectionObject {
            file: Some(fobj),
            size,
            protect,
            attributes,
            anonymous: false,
        }
    } else {
        if max_size == 0 {
            return err(STATUS_INVALID_PARAMETER);
        }
        let size = (max_size + 4095) & !4095;
        let f = unsafe {
            shmem_file_setup(
                b"ember_nt_section\0".as_ptr() as *const c_char,
                size as i64,
                0,
            )
        };
        if f.is_null() {
            return err(STATUS_NO_MEMORY);
        }
        let fobj = match Arc::new(FileObject::new(f, false), GF) {
            Ok(a) => a,
            Err(_) => {
                unsafe {
                    bindings::filp_close(f, ptr::null_mut());
                }
                return err(STATUS_NO_MEMORY);
            }
        };
        SectionObject {
            file: Some(fobj),
            size,
            protect,
            attributes,
            anonymous: true,
        }
    };
    let obj = match Arc::new(Object::Section(section), GF) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    create_named_or_anon(tgid, name, obj, args[0])
}

fn nt_open_section(args: &[u64; 12]) -> u64 {
    open_named_object(args[0], args[2], |o| matches!(o, Object::Section(_)))
}

fn ptrace_protect_to_linux(prot: u32) -> Option<u64> {
    nt_protect_to_linux(prot)
}

fn nt_map_view_of_section(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let target_pid = match process_handle_pid(tgid, args[1]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    if target_pid != current_tgid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let sec = match &*obj {
        Object::Section(s) => s,
        _ => return err(STATUS_INVALID_HANDLE),
    };
    let base_ptr = args[2];
    let offset_ptr = args[5];
    let view_size_ptr = args[6];
    let win32_protect = args[9] as u32;
    let prot_u32 = if win32_protect == 0 { sec.protect } else { win32_protect };
    let prot = match ptrace_protect_to_linux(prot_u32) {
        Some(p) => p,
        None => return err(STATUS_INVALID_PAGE_PROTECTION),
    };
    let offset: u64 = if offset_ptr != 0 {
        match unsafe { read_user::<i64>(offset_ptr) } {
            Some(v) if v >= 0 => v as u64,
            Some(_) => return err(STATUS_INVALID_PARAMETER),
            None => return err(STATUS_ACCESS_VIOLATION),
        }
    } else {
        0
    };
    if offset % 4096 != 0 || offset >= sec.size {
        return err(STATUS_INVALID_PARAMETER);
    }
    let requested_size = if view_size_ptr != 0 {
        match unsafe { read_user::<u64>(view_size_ptr) } {
            Some(v) => v,
            None => return err(STATUS_ACCESS_VIOLATION),
        }
    } else {
        0
    };
    let avail = sec.size - offset;
    let mut view_size = if requested_size == 0 {
        avail
    } else if requested_size > avail {
        return err(STATUS_INVALID_VIEW_SIZE);
    } else {
        requested_size
    };
    view_size = (view_size + 4095) & !4095;
    if view_size == 0 {
        return err(STATUS_INVALID_VIEW_SIZE);
    }
    let base_in: u64 = if base_ptr != 0 {
        match unsafe { read_user::<u64>(base_ptr) } {
            Some(v) => v,
            None => return err(STATUS_ACCESS_VIOLATION),
        }
    } else {
        0
    };
    let mut flags = MAP_SHARED;
    let fptr: *mut bindings::file = match &sec.file {
        Some(f) => f.file,
        None => {
            flags = MAP_PRIVATE | MAP_ANONYMOUS;
            ptr::null_mut()
        }
    };
    if fptr.is_null() && !sec.anonymous {
        return err(STATUS_INVALID_HANDLE);
    }
    // A requested non-null base must be page aligned; we do not force it
    // with MAP_FIXED unless it is the exact hint the caller asked for.
    let addr_in = if base_in != 0 {
        if base_in % 4096 != 0 {
            return err(STATUS_CONFLICTING_ADDRESSES);
        }
        base_in
    } else {
        0
    };
    let mapped = unsafe {
        bindings::vm_mmap(
            fptr,
            addr_in as usize,
            view_size as usize,
            prot as usize,
            flags as usize,
            offset as usize,
        )
    };
    if let Some(e) = neg_errno(mapped as i64) {
        return err(e);
    }
    let base = mapped as u64;
    if add_view(tgid, base, view_size).is_err() {
        unsafe {
            let _ = bindings::vm_munmap(base as usize, view_size as usize);
        }
        return err(STATUS_NO_MEMORY);
    }
    if base_ptr != 0 && !unsafe { write_u64_user(base_ptr, base) } {
        let _ = take_view(tgid, base);
        unsafe {
            let _ = bindings::vm_munmap(base as usize, view_size as usize);
        }
        return err(STATUS_ACCESS_VIOLATION);
    }
    if view_size_ptr != 0 && !unsafe { write_u64_user(view_size_ptr, view_size) } {
        let _ = take_view(tgid, base);
        unsafe {
            let _ = bindings::vm_munmap(base as usize, view_size as usize);
        }
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_unmap_view_of_section(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let target_pid = match process_handle_pid(tgid, args[0]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    if target_pid != current_tgid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    let base = args[1];
    if base == 0 || base % 4096 != 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    let size = match take_view(tgid, base) {
        Some(s) => s,
        None => return err(STATUS_NOT_MAPPED_VIEW),
    };
    let r = unsafe { bindings::vm_munmap(base as usize, size as usize) };
    if r < 0 {
        return err(neg_errno(r as i64).unwrap_or(STATUS_INVALID_PARAMETER));
    }
    wake_all();
    ok()
}

fn nt_query_section(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let sec = match &*obj {
        Object::Section(s) => s,
        _ => return err(STATUS_INVALID_HANDLE),
    };
    let class = args[1] as u32;
    let buf = args[2];
    let len = args[3] as u32 as usize;
    let retlen = args[4];
    if class != SECTION_BASIC_INFORMATION_CLASS {
        return err(STATUS_INVALID_INFO_CLASS);
    }
    if len < size_of::<SectionBasicInformation>() {
        return err(STATUS_INFO_LENGTH_MISMATCH);
    }
    let info = SectionBasicInformation {
        base_address: 0,
        attributes: sec.attributes | if sec.anonymous { SEC_COMMIT } else { 0 },
        _pad: 0,
        size: sec.size,
    };
    if !unsafe { write_user::<SectionBasicInformation>(buf, &info) } {
        return err(STATUS_ACCESS_VIOLATION);
    }
    if retlen != 0 {
        let _ = unsafe { write_u32_user(retlen, size_of::<SectionBasicInformation>() as u32) };
    }
    ok()
}

fn nt_allocate_virtual_memory(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let target_pid = match process_handle_pid(tgid, args[0]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    if target_pid != current_tgid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    let base_ptr = args[1];
    let size_ptr = args[3];
    let protect = args[5] as u32;
    let prot = match nt_protect_to_linux(protect) {
        Some(p) => p,
        None => return err(STATUS_INVALID_PAGE_PROTECTION),
    };
    let base_in = match unsafe { read_u64_user(base_ptr) } {
        Some(v) => v,
        None => return err(STATUS_ACCESS_VIOLATION),
    };
    let size_in = match unsafe { read_u64_user(size_ptr) } {
        Some(v) => v,
        None => return err(STATUS_ACCESS_VIOLATION),
    };
    if size_in == 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    let size = (size_in + 4095) & !4095;
    let addr = if base_in != 0 { base_in & !4095 } else { 0 };
    let mapped = unsafe {
        bindings::vm_mmap(
            ptr::null_mut(),
            addr as usize,
            size as usize,
            prot as usize,
            (MAP_PRIVATE | MAP_ANONYMOUS) as usize,
            0,
        )
    };
    if let Some(e) = neg_errno(mapped as i64) {
        return err(e);
    }
    let base = mapped as u64;
    let _ = add_view(tgid, base, size);
    if !unsafe { write_u64_user(base_ptr, base) } {
        return err(STATUS_ACCESS_VIOLATION);
    }
    if !unsafe { write_u64_user(size_ptr, size) } {
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_free_virtual_memory(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let target_pid = match process_handle_pid(tgid, args[0]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    if target_pid != current_tgid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    let base_ptr = args[1];
    let size_ptr = args[2];
    let free_type = args[3] as u32;
    let base = match unsafe { read_u64_user(base_ptr) } {
        Some(v) => v,
        None => return err(STATUS_ACCESS_VIOLATION),
    };
    let mut size = match unsafe { read_u64_user(size_ptr) } {
        Some(v) => v,
        None => return err(STATUS_ACCESS_VIOLATION),
    };
    if base == 0 || base % 4096 != 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    if size == 0 || (free_type & MEM_RELEASE) != 0 {
        if let Some(s) = take_view(tgid, base) {
            size = s;
        } else if size == 0 {
            return err(STATUS_NOT_MAPPED_VIEW);
        }
    }
    size = (size + 4095) & !4095;
    if size == 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    let r = unsafe { bindings::vm_munmap(base as usize, size as usize) };
    if r < 0 {
        return err(neg_errno(r as i64).unwrap_or(STATUS_INVALID_PARAMETER));
    }
    let _ = unsafe { write_u64_user(base_ptr, 0) };
    if (free_type & MEM_RELEASE) != 0 {
        let _ = unsafe { write_u64_user(size_ptr, 0) };
    }
    ok()
}

fn nt_read_or_write_virtual_memory(args: &[u64; 12], is_write: bool) -> u64 {
    let tgid = current_tgid();
    let target_pid = match process_handle_pid(tgid, args[0]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    if target_pid != current_tgid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    let base = args[1];
    let buffer = args[2];
    let len = args[3] as usize;
    let done_ptr = args[4];
    let chunk = len.min(16 << 20);
    let mut kbuf: KVec<u8> = match KVec::with_capacity(chunk, GF) {
        Ok(v) => v,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    if kbuf.extend_with(chunk, 0, GF).is_err() {
        return err(STATUS_NO_MEMORY);
    }
    let ok_copy = if is_write {
        unsafe { copy_from_user_bytes(kbuf.as_mut_ptr(), buffer, chunk) }
    } else {
        false
    };
    let status = if is_write {
        if ok_copy {
            unsafe {
                if copy_to_user_bytes(base, kbuf.as_ptr(), chunk) {
                    STATUS_SUCCESS
                } else {
                    STATUS_ACCESS_VIOLATION
                }
            }
        } else {
            STATUS_ACCESS_VIOLATION
        }
    } else {
        unsafe {
            if !copy_from_user_bytes(kbuf.as_mut_ptr(), base, chunk) {
                STATUS_ACCESS_VIOLATION
            } else if !copy_to_user_bytes(buffer, kbuf.as_ptr(), chunk) {
                STATUS_ACCESS_VIOLATION
            } else {
                STATUS_SUCCESS
            }
        }
    };
    if done_ptr != 0 {
        let n = if status == STATUS_SUCCESS { chunk as u64 } else { 0 };
        let _ = unsafe { write_u64_user(done_ptr, n) };
    }
    if status == STATUS_SUCCESS {
        ok()
    } else {
        err(status)
    }
}

// ---------------------------------------------------------------------------
// Process and thread calls
// ---------------------------------------------------------------------------
struct ThreadStartArg {
    gate: Arc<ThreadGate>,
}

extern "C" fn nt_thread_start_trampoline(arg: *mut c_void) -> i32 {
    let boxed = unsafe { KBox::<ThreadStartArg>::from_raw(arg as *mut ThreadStartArg) };
    // Interruptible wait: a process exit (SIGKILL) must be able to wake a
    // thread that is still parked here (for example a suspended thread that
    // was never resumed).
    match wait_until(|| boxed.gate.go.load(Ordering::SeqCst), None, true) {
        WaitOutcome::Object => {}
        _ => unsafe {
            bindings::do_exit(0);
        },
    }
    let task = current_task_raw();
    unsafe {
        let regs = task_pt_regs(task);
        let r = &mut *regs;
        *r = core::mem::zeroed();
        r.ip = boxed.gate.start_ip.load(Ordering::SeqCst) as usize;
        r.sp = boxed.gate.start_sp.load(Ordering::SeqCst) as usize;
        r.cx = boxed.gate.start_arg.load(Ordering::SeqCst) as usize;
        r.ax = 0;
        r.orig_ax = usize::MAX;
        r.flags = 0x202;
        r.__bindgen_anon_1.csx = 0x33;
        r.__bindgen_anon_2.ssx = 0x2b;
    }
    0
}

fn nt_create_process_ex(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let out_ptr = args[0];
    let parent_pid = match process_handle_pid(tgid, args[3]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    if parent_pid != current_tgid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    if (args[4] as u32) != 0 {
        // Process creation from a section (SEC_IMAGE) is not implemented yet.
        return err(STATUS_NOT_SUPPORTED);
    }
    // Allocate a stack in the parent; copy_mm duplicates this mapping into
    // the child so the child has a real user stack when its first thread
    // starts.
    let stack_size = 1usize << 20;
    let base = unsafe {
        bindings::vm_mmap(
            ptr::null_mut(),
            0,
            stack_size,
            (PROT_READ | PROT_WRITE) as usize,
            (MAP_PRIVATE | MAP_ANONYMOUS | 0x20000) as usize, // MAP_STACK
            0,
        )
    };
    if let Some(e) = neg_errno(base as i64) {
        return err(e);
    }
    let stack_base = base as u64;
    let stack_top = stack_base + stack_size as u64;
    let gate = match Arc::new(ThreadGate::new(), GF) {
        Ok(g) => g,
        Err(_) => {
            unsafe {
                let _ = bindings::vm_munmap(stack_base as usize, stack_size);
            }
            return err(STATUS_NO_MEMORY);
        }
    };
    let arg = match KBox::new(ThreadStartArg { gate: gate.clone() }, GF) {
        Ok(b) => b,
        Err(_) => {
            unsafe {
                let _ = bindings::vm_munmap(stack_base as usize, stack_size);
            }
            return err(STATUS_NO_MEMORY);
        }
    };
    let mut kargs: bindings::kernel_clone_args = unsafe { core::mem::zeroed() };
    kargs.flags = 0;
    kargs.exit_signal = SIGCHLD;
    kargs.fn_ = Some(nt_thread_start_trampoline);
    kargs.fn_arg = KBox::into_raw(arg) as *mut c_void;
    kargs.name = b"ember-nt-proc\0".as_ptr() as *const c_char;
    let pid = unsafe { bindings::kernel_clone(&mut kargs) };
    if pid < 0 {
        return err(neg_errno(pid as i64).unwrap_or(STATUS_NO_MEMORY));
    }
    let obj = match Arc::new(
        Object::Process(ProcessObject {
            pid,
            initial_stack: stack_top,
            gate: Some(gate),
        }),
        GF,
    ) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    let h = match alloc_handle(tgid, obj) {
        Ok(h) => h,
        Err(e) => return err(e),
    };
    if !unsafe { write_u64_user(out_ptr, h) } {
        let _ = close_handle(tgid, h);
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_create_thread_ex(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let out_ptr = args[0];
    let target_process_handle = args[3];
    let start_routine = args[4];
    let argument = args[5];
    let create_flags = args[6] as u32;
    let stack_size_in = args[8] as usize;
    if start_routine == 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    let suspended = create_flags & CREATE_SUSPENDED != 0;

    // Target is either the current process or a parked process created by
    // NtCreateProcessEx.
    let mut target_pid = current_tgid();
    let mut parked_process_stack = 0u64;
    let mut parked_gate: Option<Arc<ThreadGate>> = None;
    if target_process_handle != CURRENT_PROCESS_HANDLE {
        let obj = match lookup_handle(tgid, target_process_handle) {
            Ok(o) => o,
            Err(e) => return err(e),
        };
        match &*obj {
            Object::Process(p) => {
                target_pid = p.pid;
                if let Some(g) = &p.gate {
                    if p.initial_stack != 0 {
                        parked_process_stack = p.initial_stack;
                        parked_gate = Some(g.clone());
                    }
                }
            }
            _ => return err(STATUS_INVALID_HANDLE),
        }
    }

    if let Some(gate) = parked_gate {
        // Start the first thread of a parked child process.
        let stack_top = parked_process_stack;
        if stack_top == 0 {
            return err(STATUS_INVALID_PARAMETER);
        }
        let start_sp = stack_top - 8;
        gate.set_start(start_routine, start_sp, argument);
        if suspended {
            gate.suspended.store(1, Ordering::SeqCst);
        } else {
            gate.go.store(true, Ordering::SeqCst);
            wake_all();
        }
        let obj = match Arc::new(
            Object::Thread(ThreadObject {
                tid: target_pid,
                start_address: core::sync::atomic::AtomicU64::new(start_routine),
                gate: Some(gate),
            }),
            GF,
        ) {
            Ok(o) => o,
            Err(_) => return err(STATUS_NO_MEMORY),
        };
        let h = match alloc_handle(tgid, obj) {
            Ok(h) => h,
            Err(e) => return err(e),
        };
        if !unsafe { write_u64_user(out_ptr, h) } {
            let _ = close_handle(tgid, h);
            return err(STATUS_ACCESS_VIOLATION);
        }
        return ok();
    }

    if target_pid != current_tgid() {
        return err(STATUS_NOT_SUPPORTED);
    }

    let stack_size = if stack_size_in == 0 {
        256usize << 10
    } else {
        (stack_size_in + 4095) & !4095
    };
    if stack_size < 4096 || stack_size > (16 << 20) {
        return err(STATUS_INVALID_PARAMETER);
    }
    let base = unsafe {
        bindings::vm_mmap(
            ptr::null_mut(),
            0,
            stack_size,
            (PROT_READ | PROT_WRITE) as usize,
            (MAP_PRIVATE | MAP_ANONYMOUS | 0x20000) as usize,
            0,
        )
    };
    if let Some(e) = neg_errno(base as i64) {
        return err(e);
    }
    let stack_top = base as u64 + stack_size as u64;
    let gate = match Arc::new(ThreadGate::new(), GF) {
        Ok(g) => g,
        Err(_) => {
            unsafe {
                let _ = bindings::vm_munmap(base as usize, stack_size);
            }
            return err(STATUS_NO_MEMORY);
        }
    };
    gate.set_start(start_routine, stack_top - 8, argument);
    if suspended {
        gate.suspended.store(1, Ordering::SeqCst);
    } else {
        gate.go.store(true, Ordering::SeqCst);
    }
    let arg = match KBox::new(ThreadStartArg { gate: gate.clone() }, GF) {
        Ok(b) => b,
        Err(_) => {
            unsafe {
                let _ = bindings::vm_munmap(base as usize, stack_size);
            }
            return err(STATUS_NO_MEMORY);
        }
    };
    let mut kargs: bindings::kernel_clone_args = unsafe { core::mem::zeroed() };
    kargs.flags = CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM | CLONE_UNTRACED;
    kargs.exit_signal = 0;
    kargs.fn_ = Some(nt_thread_start_trampoline);
    kargs.fn_arg = KBox::into_raw(arg) as *mut c_void;
    kargs.name = b"ember-nt-thr\0".as_ptr() as *const c_char;
    let tid = unsafe { bindings::kernel_clone(&mut kargs) };
    if tid < 0 {
        return err(neg_errno(tid as i64).unwrap_or(STATUS_NO_MEMORY));
    }
    let obj = match Arc::new(
        Object::Thread(ThreadObject {
            tid,
            start_address: core::sync::atomic::AtomicU64::new(start_routine),
            gate: Some(gate),
        }),
        GF,
    ) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    let h = match alloc_handle(tgid, obj) {
        Ok(h) => h,
        Err(e) => return err(e),
    };
    if !unsafe { write_u64_user(out_ptr, h) } {
        let _ = close_handle(tgid, h);
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_resume_thread(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let (tid, _) = match thread_handle_info(tgid, args[0]) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(_) => {
            // pseudo thread handle: current thread is running
            if tid == current_tid() {
                if args[1] != 0 {
                    let _ = unsafe { write_u32_user(args[1], 0) };
                }
                return ok();
            }
            return err(STATUS_INVALID_HANDLE);
        }
    };
    let t = match &*obj {
        Object::Thread(t) => t,
        _ => return err(STATUS_INVALID_HANDLE),
    };
    let prev = if let Some(g) = &t.gate {
        let old = g.suspended.load(Ordering::SeqCst);
        if old > 0 {
            let new = old - 1;
            g.suspended.store(new, Ordering::SeqCst);
            if new == 0 {
                g.start();
            }
        }
        old.max(0) as u32
    } else {
        // Opened thread: we do not track its Linux suspend state.
        return err(STATUS_NOT_SUPPORTED);
    };
    if args[1] != 0 {
        let _ = unsafe { write_u32_user(args[1], prev) };
    }
    ok()
}

fn nt_suspend_thread(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let obj = match lookup_handle(tgid, args[0]) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let t = match &*obj {
        Object::Thread(t) => t,
        _ => return err(STATUS_INVALID_HANDLE),
    };
    if let Some(g) = &t.gate {
        if g.go.load(Ordering::SeqCst) {
            // The thread is already running in user mode; suspending a
            // running Linux task is not implemented yet.
            return err(STATUS_NOT_SUPPORTED);
        }
        let old = g.suspended.fetch_add(1, Ordering::SeqCst);
        if args[1] != 0 {
            let _ = unsafe { write_u32_user(args[1], old.max(0) as u32) };
        }
        ok()
    } else {
        err(STATUS_NOT_SUPPORTED)
    }
}

fn nt_terminate_thread(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let (tid, _) = match thread_handle_info(tgid, args[0]) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    if tid == current_tid() {
        let status = (args[1] as i64) & 0xff;
        // Linux exit status is 8 bits; preserve the low byte.
        unsafe {
            bindings::do_exit(status as isize);
        }
    }
    err(STATUS_NOT_SUPPORTED)
}

fn nt_terminate_process(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let pid = match process_handle_pid(tgid, args[0]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    if pid == tgid {
        let status = ((args[1] as i64) & 0xff) << 8;
        unsafe {
            bindings::do_group_exit(status as i32);
        }
    }
    err(STATUS_NOT_SUPPORTED)
}

fn nt_open_process(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let out_ptr = args[0];
    let client_ptr = args[3];
    let pid = if client_ptr != 0 {
        let cid = match unsafe { read_user::<ClientId>(client_ptr) } {
            Some(c) => c,
            None => return err(STATUS_ACCESS_VIOLATION),
        };
        let p = cid.unique_process as i32;
        if p <= 0 {
            return err(STATUS_INVALID_CID);
        }
        p
    } else {
        return err(STATUS_INVALID_PARAMETER);
    };
    let task = unsafe { bindings::find_get_task_by_vpid(pid) };
    if task.is_null() {
        return err(STATUS_INVALID_CID);
    }
    unsafe {
        bindings::__put_task_struct(task);
    }
    let obj = match Arc::new(
        Object::Process(ProcessObject {
            pid,
            initial_stack: 0,
            gate: None,
        }),
        GF,
    ) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    let h = match alloc_handle(tgid, obj) {
        Ok(h) => h,
        Err(e) => return err(e),
    };
    if !unsafe { write_u64_user(out_ptr, h) } {
        let _ = close_handle(tgid, h);
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_open_thread(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let out_ptr = args[0];
    let client_ptr = args[3];
    if client_ptr == 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    let cid = match unsafe { read_user::<ClientId>(client_ptr) } {
        Some(c) => c,
        None => return err(STATUS_ACCESS_VIOLATION),
    };
    let tid = cid.unique_thread as i32;
    if tid <= 0 {
        return err(STATUS_INVALID_CID);
    }
    let task = unsafe { bindings::find_get_task_by_vpid(tid) };
    if task.is_null() {
        return err(STATUS_INVALID_CID);
    }
    unsafe {
        bindings::__put_task_struct(task);
    }
    let obj = match Arc::new(
        Object::Thread(ThreadObject {
            tid,
            start_address: core::sync::atomic::AtomicU64::new(0),
            gate: None,
        }),
        GF,
    ) {
        Ok(o) => o,
        Err(_) => return err(STATUS_NO_MEMORY),
    };
    let h = match alloc_handle(tgid, obj) {
        Ok(h) => h,
        Err(e) => return err(e),
    };
    if !unsafe { write_u64_user(out_ptr, h) } {
        let _ = close_handle(tgid, h);
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_query_information_process(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let pid = match process_handle_pid(tgid, args[0]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    let class = args[1] as u32;
    let buf = args[2];
    let len = args[3] as u32 as usize;
    let retlen = args[4];
    match class {
        PROCESS_BASIC_INFORMATION_CLASS => {
            if len < size_of::<ProcessBasicInformation>() {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let info = ProcessBasicInformation {
                exit_status: 0,
                _pad: 0,
                peb_base_address: 0,
                affinity_mask: 1,
                base_priority: 8,
                _pad2: 0,
                unique_process_id: pid as u64,
                inherited_from_unique_process_id: 0,
            };
            if !unsafe { write_user::<ProcessBasicInformation>(buf, &info) } {
                return err(STATUS_ACCESS_VIOLATION);
            }
            if retlen != 0 {
                let _ = unsafe { write_u32_user(retlen, size_of::<ProcessBasicInformation>() as u32) };
            }
            ok()
        }
        PROCESS_HANDLE_COUNT_CLASS => {
            if len < 4 {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let n = count_handles(pid) as u32;
            if !unsafe { write_u32_user(buf, n) } {
                return err(STATUS_ACCESS_VIOLATION);
            }
            if retlen != 0 {
                let _ = unsafe { write_u32_user(retlen, 4) };
            }
            ok()
        }
        _ => err(STATUS_INVALID_INFO_CLASS),
    }
}

fn nt_query_information_thread(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let (tid, start_addr) = match thread_handle_info(tgid, args[0]) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    let class = args[1] as u32;
    let buf = args[2];
    let len = args[3] as u32 as usize;
    let retlen = args[4];
    match class {
        THREAD_BASIC_INFORMATION_CLASS => {
            if len < size_of::<ThreadBasicInformation>() {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let info = ThreadBasicInformation {
                exit_status: 0,
                _pad: 0,
                teb_base_address: 0,
                client_id: ClientId {
                    unique_process: tgid as u64,
                    unique_thread: tid as u64,
                },
                affinity_mask: 1,
                priority: 0,
                base_priority: 8,
            };
            if !unsafe { write_user::<ThreadBasicInformation>(buf, &info) } {
                return err(STATUS_ACCESS_VIOLATION);
            }
            if retlen != 0 {
                let _ = unsafe { write_u32_user(retlen, size_of::<ThreadBasicInformation>() as u32) };
            }
            ok()
        }
        THREAD_QUERY_WIN32_START_ADDRESS_CLASS => {
            if len < 8 {
                return err(STATUS_INFO_LENGTH_MISMATCH);
            }
            let sa = start_addr.unwrap_or(0);
            if !unsafe { write_u64_user(buf, sa) } {
                return err(STATUS_ACCESS_VIOLATION);
            }
            if retlen != 0 {
                let _ = unsafe { write_u32_user(retlen, 8) };
            }
            ok()
        }
        _ => err(STATUS_INVALID_INFO_CLASS),
    }
}

fn nt_duplicate_object(args: &[u64; 12]) -> u64 {
    let tgid = current_tgid();
    let src_pid = match process_handle_pid(tgid, args[0]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    let src_handle = args[1];
    let dst_pid = match process_handle_pid(tgid, args[2]) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    let target_ptr = args[3];
    let options = args[6] as u32;
    let obj = match lookup_handle(src_pid, src_handle) {
        Ok(o) => o,
        Err(e) => return err(e),
    };
    let requested = if target_ptr != 0 {
        match unsafe { read_u64_user(target_ptr) } {
            Some(v) => v,
            None => return err(STATUS_ACCESS_VIOLATION),
        }
    } else {
        0
    };
    let mut new_handle = 0u64;
    if target_ptr == 0 && (options & DUPLICATE_CLOSE_SOURCE) != 0 {
        if let Ok(o) = remove_handle(src_pid, src_handle) {
            drop(o);
        }
        return ok();
    }
    if requested == 0 {
        match alloc_handle(dst_pid, obj) {
            Ok(h) => new_handle = h,
            Err(e) => return err(e),
        }
    } else {
        if src_pid == dst_pid && requested == src_handle {
            if (options & DUPLICATE_CLOSE_SOURCE) != 0 {
                let _ = close_handle(src_pid, src_handle);
            }
            return ok();
        }
        match insert_handle(dst_pid, requested, obj) {
            Ok(()) => new_handle = requested,
            Err(e) => return err(e),
        }
    }
    if (options & DUPLICATE_CLOSE_SOURCE) != 0 {
        if let Ok(o) = remove_handle(src_pid, src_handle) {
            drop(o);
        }
    }
    if target_ptr != 0 && !unsafe { write_u64_user(target_ptr, new_handle) } {
        let _ = close_handle(dst_pid, new_handle);
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

// ---------------------------------------------------------------------------
// Context and exceptions
// ---------------------------------------------------------------------------
fn current_regs(regs: *mut bindings::pt_regs) -> &'static mut bindings::pt_regs {
    unsafe { &mut *regs }
}

fn context_from_regs(r: &bindings::pt_regs) -> Context {
    let mut ctx: Context = unsafe { core::mem::zeroed() };
    ctx.context_flags = CONTEXT_FULL | CONTEXT_SEGMENTS | CONTEXT_DEBUG_REGISTERS;
    ctx.mxcsr = 0x1f80;
    ctx.seg_cs = unsafe { r.__bindgen_anon_1.cs };
    ctx.seg_ds = 0x2b;
    ctx.seg_es = 0x2b;
    ctx.seg_fs = 0x2b;
    ctx.seg_gs = 0x2b;
    ctx.seg_ss = unsafe { r.__bindgen_anon_2.ss };
    ctx.eflags = r.flags as u32;
    ctx.rax = r.orig_ax as u64;
    ctx.rcx = r.cx as u64;
    ctx.rdx = r.dx as u64;
    ctx.rbx = r.bx as u64;
    ctx.rsp = r.sp as u64;
    ctx.rbp = r.bp as u64;
    ctx.rsi = r.si as u64;
    ctx.rdi = r.di as u64;
    ctx.r8 = r.r8 as u64;
    ctx.r9 = r.r9 as u64;
    ctx.r10 = r.r10 as u64;
    ctx.r11 = r.r11 as u64;
    ctx.r12 = r.r12 as u64;
    ctx.r13 = r.r13 as u64;
    ctx.r14 = r.r14 as u64;
    ctx.r15 = r.r15 as u64;
    ctx.rip = r.ip as u64;
    ctx
}

fn context_to_regs(r: &mut bindings::pt_regs, ctx: &Context) {
    if ctx.context_flags & CONTEXT_CONTROL != 0 {
        r.ip = ctx.rip as usize;
        r.sp = ctx.rsp as usize;
        r.flags = ctx.eflags as usize;
        if ctx.seg_cs != 0 {
            r.__bindgen_anon_1.csx = ctx.seg_cs as u64;
        }
        if ctx.seg_ss != 0 {
            r.__bindgen_anon_2.ssx = ctx.seg_ss as u64;
        }
    }
    if ctx.context_flags & CONTEXT_INTEGER != 0 {
        r.ax = ctx.rax as usize;
        r.cx = ctx.rcx as usize;
        r.dx = ctx.rdx as usize;
        r.bx = ctx.rbx as usize;
        r.bp = ctx.rbp as usize;
        r.si = ctx.rsi as usize;
        r.di = ctx.rdi as usize;
        r.r8 = ctx.r8 as usize;
        r.r9 = ctx.r9 as usize;
        r.r10 = ctx.r10 as usize;
        r.r11 = ctx.r11 as usize;
        r.r12 = ctx.r12 as usize;
        r.r13 = ctx.r13 as usize;
        r.r14 = ctx.r14 as usize;
        r.r15 = ctx.r15 as usize;
    }
}

fn nt_get_context_thread(args: &[u64; 12], regs: *mut bindings::pt_regs) -> u64 {
    let tgid = current_tgid();
    let (tid, _) = match thread_handle_info(tgid, args[0]) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    if tid != current_tid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    let ctx = context_from_regs(current_regs(regs));
    if !unsafe { write_user::<Context>(args[1], &ctx) } {
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_set_context_thread(args: &[u64; 12], regs: *mut bindings::pt_regs) -> u64 {
    let tgid = current_tgid();
    let (tid, _) = match thread_handle_info(tgid, args[0]) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    if tid != current_tid() {
        return err(STATUS_NOT_SUPPORTED);
    }
    let ctx = match unsafe { read_user::<Context>(args[1]) } {
        Some(c) => c,
        None => return err(STATUS_ACCESS_VIOLATION),
    };
    if ctx.context_flags & (CONTEXT_CONTROL | CONTEXT_INTEGER) == 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    context_to_regs(current_regs(regs), &ctx);
    ok()
}

fn nt_continue(args: &[u64; 12], regs: *mut bindings::pt_regs) -> u64 {
    let mut ctx = match unsafe { read_user::<Context>(args[0]) } {
        Some(c) => c,
        None => return err(STATUS_ACCESS_VIOLATION),
    };
    if ctx.context_flags & (CONTEXT_CONTROL | CONTEXT_INTEGER) == 0 {
        ctx.context_flags = CONTEXT_FULL;
    }
    if ctx.rip == 0 || ctx.rsp == 0 {
        return err(STATUS_INVALID_PARAMETER);
    }
    context_to_regs(current_regs(regs), &ctx);
    // do_syscall_64 writes our return value to regs->ax, so return the
    // resumed context's RAX instead of a status.
    ctx.rax
}

fn nt_raise_exception(args: &[u64; 12]) -> u64 {
    let mut code = 0u32;
    let mut address = 0u64;
    let mut params = [0u64; 4];
    if args[0] != 0 {
        if let Some(rec) = unsafe { read_user::<ExceptionRecord>(args[0]) } {
            code = rec.exception_code;
            address = rec.exception_address;
            let n = rec.number_parameters.min(4) as usize;
            for i in 0..n {
                params[i] = rec.exception_information[i];
            }
        }
    }
    if args[1] != 0 {
        if let Some(ctx) = unsafe { read_user::<Context>(args[1]) } {
            address = ctx.rip;
        }
    }
    pr_err!(
        "ember-nt: raised Windows exception 0x{:08X} at 0x{:016X} (first_chance={}) params=0x{:X},0x{:X}\n",
        code,
        address,
        args[2] != 0,
        params[0],
        params[1]
    );
    unsafe {
        bindings::do_group_exit(SIGSEGV);
    }
}

fn nt_raise_hard_error(args: &[u64; 12]) -> u64 {
    pr_err!(
        "ember-nt: hard error status=0x{:08X} parameters={}\n",
        args[0] as u32,
        args[1]
    );
    err(STATUS_NOT_IMPLEMENTED)
}

// ---------------------------------------------------------------------------
// Miscellaneous calls
// ---------------------------------------------------------------------------
fn nt_delay_execution(args: &[u64; 12]) -> u64 {
    let alertable = args[0] != 0;
    let timeout = match read_timeout(args[1]) {
        Ok(Some(t)) => t,
        Ok(None) => return ok(),
        Err(e) => return err(e),
    };
    if timeout == 0 {
        return ok();
    }
    match wait_until(|| false, Some(timeout), alertable) {
        WaitOutcome::Alerted => err(STATUS_ALERTED),
        _ => ok(),
    }
}

fn nt_query_performance_counter(args: &[u64; 12]) -> u64 {
    let mut ts: bindings::timespec64 = unsafe { core::mem::zeroed() };
    unsafe {
        bindings::ktime_get_real_ts64(&mut ts);
    }
    let counter = (ts.tv_sec as u64)
        .saturating_mul(10_000_000)
        .saturating_add((ts.tv_nsec as u64) / 100);
    if args[0] != 0 && !unsafe { write_u64_user(args[0], counter) } {
        return err(STATUS_ACCESS_VIOLATION);
    }
    if args[1] != 0 && !unsafe { write_u64_user(args[1], 10_000_000) } {
        return err(STATUS_ACCESS_VIOLATION);
    }
    ok()
}

fn nt_yield_execution() -> u64 {
    unsafe {
        bindings::schedule();
    }
    ok()
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------
pub fn dispatch(nr: u32, args: &[u64; 12], regs: *mut bindings::pt_regs) -> u64 {
    match nr {
        NT_CLOSE => {
            let tgid = current_tgid();
            close_handle(tgid, args[0]) as u64
        }
        NT_DUPLICATE_OBJECT => nt_duplicate_object(args),
        NT_OPEN_PROCESS => nt_open_process(args),
        NT_OPEN_THREAD => nt_open_thread(args),
        NT_QUERY_INFORMATION_PROCESS => nt_query_information_process(args),
        NT_QUERY_INFORMATION_THREAD => nt_query_information_thread(args),
        NT_CREATE_PROCESS | NT_CREATE_PROCESS_EX => nt_create_process_ex(args),
        NT_CREATE_USER_PROCESS => err(STATUS_NOT_IMPLEMENTED),
        NT_CREATE_THREAD | NT_CREATE_THREAD_EX => nt_create_thread_ex(args),
        NT_RESUME_THREAD => nt_resume_thread(args),
        NT_SUSPEND_THREAD => nt_suspend_thread(args),
        NT_TERMINATE_THREAD => nt_terminate_thread(args),
        NT_TERMINATE_PROCESS => nt_terminate_process(args),
        NT_CREATE_FILE => nt_create_or_open_file(args, false),
        NT_OPEN_FILE => nt_create_or_open_file(args, true),
        NT_READ_FILE => nt_read_or_write_file(args, false),
        NT_WRITE_FILE => nt_read_or_write_file(args, true),
        NT_QUERY_INFORMATION_FILE => nt_query_information_file(args),
        NT_SET_INFORMATION_FILE => nt_set_information_file(args),
        NT_FLUSH_BUFFERS_FILE => {
            let tgid = current_tgid();
            match lookup_file(tgid, args[0]) {
                Ok(f) => match file::file_flush(&f) {
                    Ok(()) => ok(),
                    Err(e) => err(e),
                },
                Err(e) => err(e),
            }
        }
        NT_CREATE_EVENT => nt_create_event(args),
        NT_OPEN_EVENT => nt_open_event(args),
        NT_SET_EVENT => nt_set_event(args, false),
        NT_CLEAR_EVENT | NT_RESET_EVENT => nt_set_event(args, true),
        NT_CREATE_MUTANT => nt_create_mutant(args),
        NT_OPEN_MUTANT => nt_open_mutant(args),
        NT_RELEASE_MUTANT => nt_release_mutant(args),
        NT_CREATE_SEMAPHORE => nt_create_semaphore(args),
        NT_OPEN_SEMAPHORE => nt_open_semaphore(args),
        NT_RELEASE_SEMAPHORE => nt_release_semaphore(args),
        NT_WAIT_FOR_SINGLE_OBJECT => nt_wait_for_single_object(args),
        NT_WAIT_FOR_MULTIPLE_OBJECTS => nt_wait_for_multiple_objects(args),
        NT_CREATE_SECTION => nt_create_section(args),
        NT_OPEN_SECTION => nt_open_section(args),
        NT_MAP_VIEW_OF_SECTION => nt_map_view_of_section(args),
        NT_UNMAP_VIEW_OF_SECTION => nt_unmap_view_of_section(args),
        NT_QUERY_SECTION => nt_query_section(args),
        NT_ALLOCATE_VIRTUAL_MEMORY => nt_allocate_virtual_memory(args),
        NT_FREE_VIRTUAL_MEMORY => nt_free_virtual_memory(args),
        NT_PROTECT_VIRTUAL_MEMORY => err(STATUS_NOT_SUPPORTED),
        NT_READ_VIRTUAL_MEMORY => nt_read_or_write_virtual_memory(args, false),
        NT_WRITE_VIRTUAL_MEMORY => nt_read_or_write_virtual_memory(args, true),
        NT_QUERY_VIRTUAL_MEMORY => err(STATUS_NOT_IMPLEMENTED),
        NT_GET_CONTEXT_THREAD => nt_get_context_thread(args, regs),
        NT_SET_CONTEXT_THREAD => nt_set_context_thread(args, regs),
        NT_CONTINUE => nt_continue(args, regs),
        NT_RAISE_EXCEPTION => nt_raise_exception(args),
        NT_RAISE_HARD_ERROR => nt_raise_hard_error(args),
        NT_DELAY_EXECUTION => nt_delay_execution(args),
        NT_QUERY_PERFORMANCE_COUNTER => nt_query_performance_counter(args),
        NT_YIELD_EXECUTION => nt_yield_execution(),
        NT_QUERY_SYSTEM_INFORMATION | NT_QUERY_OBJECT | NT_SET_INFORMATION_PROCESS
        | NT_SET_INFORMATION_THREAD => err(STATUS_NOT_IMPLEMENTED),
        _ => err(STATUS_NOT_IMPLEMENTED),
    }
}

pub fn fault_report(sig: i32, code: i32, addr: u64) {
    let task = current_task_raw();
    let personality = unsafe { (*task).personality };
    if (personality & crate::EMBER_NT_PERSONALITY_BIT) == 0 {
        return;
    }
    let exception_code = match sig {
        4 => 0xC000_0094u32,  // SIGILL -> STATUS_ILLEGAL_INSTRUCTION? SIGILL is 4
        8 => 0xC000_0094u32,  // SIGFPE
        11 => STATUS_ACCESS_VIOLATION,
        7 => STATUS_ACCESS_VIOLATION, // SIGBUS
        _ => STATUS_ACCESS_VIOLATION,
    };
    let exception_code = if sig == 4 { 0xC000_001Du32 } else { exception_code };
    let regs = unsafe { task_pt_regs(task) };
    let rip = if regs.is_null() { 0 } else { unsafe { (*regs).ip } };
    let rsp = if regs.is_null() { 0 } else { unsafe { (*regs).sp } };
    pr_err!(
        "ember-nt: unhandled Windows exception 0x{:08X} in pid {} (si_code={}) at RIP=0x{:016X} RSP=0x{:016X} fault_addr=0x{:016X}\n",
        exception_code,
        unsafe { (*task).tgid },
        code,
        rip,
        rsp,
        addr
    );
}
