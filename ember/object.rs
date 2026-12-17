// SPDX-License-Identifier: GPL-2.0
//
// Windows NT kernel objects and the per-process handle table.
//
// Every object lives behind an Arc.  A handle is an entry in the handle
// table of a process (keyed by Linux tgid), so handles can be shared by
// threads, duplicated and passed to other processes.  Object wait state
// is held in atomics and waits use a kernel wait queue.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, Ordering};

use kernel::bindings;
use kernel::ffi::c_void;
use kernel::prelude::*;
use kernel::sync::Arc;

use crate::ntdef::*;

pub const CURRENT_PROCESS_HANDLE: u64 = u64::MAX;
pub const CURRENT_THREAD_HANDLE: u64 = u64::MAX - 1;

// ---------------------------------------------------------------------------
// Objects
// ---------------------------------------------------------------------------
pub struct FileObject {
    pub file: *mut bindings::file,
    pub offset: AtomicI64,
    pub directory: bool,
}

// SAFETY: FileObject only exposes the file through kernel helpers, and the
// offset is atomic.  filp_close() happens once in Drop.
unsafe impl Send for FileObject {}
unsafe impl Sync for FileObject {}

impl FileObject {
    pub fn new(file: *mut bindings::file, directory: bool) -> Self {
        Self {
            file,
            offset: AtomicI64::new(0),
            directory,
        }
    }
}

impl Drop for FileObject {
    fn drop(&mut self) {
        if !self.file.is_null() {
            // SAFETY: filp_open() returned this reference and we own it.
            unsafe {
                bindings::filp_close(self.file, ptr::null_mut());
            }
        }
    }
}

pub struct EventObject {
    pub manual_reset: bool,
    pub signaled: AtomicBool,
}

impl EventObject {
    pub fn new(manual_reset: bool, signaled: bool) -> Self {
        Self {
            manual_reset,
            signaled: AtomicBool::new(signaled),
        }
    }

    pub fn is_signaled(&self) -> bool {
        self.signaled.load(Ordering::SeqCst)
    }

    pub fn consume(&self) -> bool {
        if self.is_signaled() {
            if !self.manual_reset {
                self.signaled.store(false, Ordering::SeqCst);
            }
            true
        } else {
            false
        }
    }
}

pub struct MutantObject {
    pub owner_tid: AtomicI32,
    pub recursion: AtomicU32,
    pub abandoned: AtomicBool,
}

impl MutantObject {
    pub fn new(initial_owner: bool) -> Self {
        let tid = if initial_owner { current_tid() } else { 0 };
        Self {
            owner_tid: AtomicI32::new(tid),
            recursion: AtomicU32::new(if initial_owner { 1 } else { 0 }),
            abandoned: AtomicBool::new(false),
        }
    }

    pub fn try_acquire(&self, tid: i32) -> Option<bool> {
        let owner = self.owner_tid.load(Ordering::SeqCst);
        if owner == tid && tid != 0 {
            self.recursion.fetch_add(1, Ordering::SeqCst);
            return Some(self.abandoned.swap(false, Ordering::SeqCst));
        }
        if owner == 0
            && self
                .owner_tid
                .compare_exchange(0, tid, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            self.recursion.store(1, Ordering::SeqCst);
            return Some(self.abandoned.swap(false, Ordering::SeqCst));
        }
        None
    }

    pub fn is_owned_by(&self, tid: i32) -> bool {
        let owner = self.owner_tid.load(Ordering::SeqCst);
        owner != 0 && owner == tid
    }

    pub fn is_free(&self) -> bool {
        self.owner_tid.load(Ordering::SeqCst) == 0
    }

    pub fn release(&self, tid: i32) -> Result<u32, u32> {
        if self.owner_tid.load(Ordering::SeqCst) != tid {
            return Err(STATUS_MUTANT_NOT_OWNED);
        }
        let prev = self.recursion.load(Ordering::SeqCst);
        if prev > 1 {
            self.recursion.store(prev - 1, Ordering::SeqCst);
            return Ok(prev);
        }
        self.recursion.store(0, Ordering::SeqCst);
        self.owner_tid.store(0, Ordering::SeqCst);
        wake_all();
        Ok(prev)
    }

    pub fn abandon(&self) {
        if self.owner_tid.load(Ordering::SeqCst) != 0 {
            self.abandoned.store(true, Ordering::SeqCst);
            self.recursion.store(0, Ordering::SeqCst);
            self.owner_tid.store(0, Ordering::SeqCst);
            wake_all();
        }
    }
}

pub struct SemaphoreObject {
    pub count: AtomicI32,
    pub max_count: i32,
}

impl SemaphoreObject {
    pub fn try_acquire(&self) -> bool {
        loop {
            let cur = self.count.load(Ordering::SeqCst);
            if cur <= 0 {
                return false;
            }
            if self
                .count
                .compare_exchange(cur, cur - 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                return true;
            }
        }
    }

    pub fn is_ready(&self) -> bool {
        self.count.load(Ordering::SeqCst) > 0
    }

    pub fn release(&self, count: i32) -> Result<u32, u32> {
        if count <= 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        loop {
            let cur = self.count.load(Ordering::SeqCst);
            if cur > self.max_count - count {
                return Err(STATUS_SEMAPHORE_LIMIT_EXCEEDED);
            }
            if self
                .count
                .compare_exchange(cur, cur + count, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                wake_all();
                return Ok(cur as u32);
            }
        }
    }
}

pub struct SectionObject {
    pub file: Option<Arc<FileObject>>,
    pub size: u64,
    pub protect: u32,
    pub attributes: u32,
    pub anonymous: bool,
}

pub struct ProcessObject {
    pub pid: i32,
    pub initial_stack: u64,
    pub gate: Option<Arc<ThreadGate>>,
}

pub struct ThreadGate {
    pub go: AtomicBool,
    pub suspended: AtomicI32,
    pub start_ip: AtomicU64,
    pub start_sp: AtomicU64,
    pub start_arg: AtomicU64,
}

impl ThreadGate {
    pub fn new() -> Self {
        Self {
            go: AtomicBool::new(false),
            suspended: AtomicI32::new(0),
            start_ip: AtomicU64::new(0),
            start_sp: AtomicU64::new(0),
            start_arg: AtomicU64::new(0),
        }
    }

    pub fn set_start(&self, ip: u64, sp: u64, arg: u64) {
        self.start_ip.store(ip, Ordering::SeqCst);
        self.start_sp.store(sp, Ordering::SeqCst);
        self.start_arg.store(arg, Ordering::SeqCst);
    }

    pub fn start(&self) {
        self.go.store(true, Ordering::SeqCst);
        wake_all();
    }
}

pub struct ThreadObject {
    pub tid: i32,
    pub start_address: AtomicU64,
    pub gate: Option<Arc<ThreadGate>>,
}

pub enum Object {
    File(Arc<FileObject>),
    Event(EventObject),
    Mutant(MutantObject),
    Semaphore(SemaphoreObject),
    Section(SectionObject),
    Process(ProcessObject),
    Thread(ThreadObject),
}

impl Object {
    pub fn type_name(&self) -> &'static [u8] {
        match self {
            Object::File(_) => b"File",
            Object::Event(_) => b"Event",
            Object::Mutant(_) => b"Mutant",
            Object::Semaphore(_) => b"Semaphore",
            Object::Section(_) => b"Section",
            Object::Process(_) => b"Process",
            Object::Thread(_) => b"Thread",
        }
    }
}

pub fn current_task_raw() -> *mut bindings::task_struct {
    unsafe { bindings::get_current() }
}

pub fn current_tid() -> i32 {
    unsafe { (*current_task_raw()).pid }
}

pub fn current_tgid() -> i32 {
    unsafe { (*current_task_raw()).tgid }
}

// ---------------------------------------------------------------------------
// Global state (handle tables, named objects, mapped views, dead tasks)
// ---------------------------------------------------------------------------
struct HandleEntry {
    tgid: i32,
    handle: u64,
    obj: Option<Arc<Object>>,
}

struct NamedEntry {
    name: KVec<u8>,
    obj: Option<Arc<Object>>,
}

pub struct ViewEntry {
    pub tgid: i32,
    pub base: u64,
    pub size: u64,
}

struct GlobalData {
    handles: KVec<HandleEntry>,
    named: KVec<NamedEntry>,
    views: KVec<ViewEntry>,
    dead_tids: KVec<i32>,
    dead_pids: KVec<i32>,
}

struct Global {
    mutex: UnsafeCell<bindings::mutex>,
    key: UnsafeCell<bindings::lock_class_key>,
    data: UnsafeCell<MaybeUninit<GlobalData>>,
}

// SAFETY: all access goes through the raw kernel mutex.
unsafe impl Sync for Global {}

static GLOBAL: Global = Global {
    mutex: UnsafeCell::new(unsafe { core::mem::zeroed() }),
    key: UnsafeCell::new(unsafe { core::mem::zeroed() }),
    data: UnsafeCell::new(MaybeUninit::uninit()),
};

struct WaitQueueBox {
    head: UnsafeCell<bindings::wait_queue_head>,
    key: UnsafeCell<bindings::lock_class_key>,
}

// SAFETY: the wait queue has its own kernel spinlock and is initialised once.
unsafe impl Sync for WaitQueueBox {}

static WAITQ: WaitQueueBox = WaitQueueBox {
    head: UnsafeCell::new(unsafe { core::mem::zeroed() }),
    key: UnsafeCell::new(unsafe { core::mem::zeroed() }),
};

fn waitq_ptr() -> *mut bindings::wait_queue_head {
    WAITQ.head.get()
}

pub fn wake_all() {
    unsafe {
        bindings::__wake_up(waitq_ptr(), 3, 0, ptr::null_mut());
    }
}

struct GlobalGuard;

impl Drop for GlobalGuard {
    fn drop(&mut self) {
        unsafe {
            bindings::mutex_unlock(GLOBAL.mutex.get());
        }
    }
}

fn global_lock() -> GlobalGuard {
    unsafe {
        bindings::mutex_lock(GLOBAL.mutex.get());
    }
    GlobalGuard
}

unsafe fn global_data() -> &'static mut GlobalData {
    unsafe { &mut *((*GLOBAL.data.get()).as_mut_ptr()) }
}

pub fn init() {
    unsafe {
        bindings::__mutex_init(
            GLOBAL.mutex.get(),
            b"ember_nt_global\0".as_ptr() as *const _,
            GLOBAL.key.get(),
        );
        bindings::__init_waitqueue_head(
            waitq_ptr(),
            b"ember_nt_wait\0".as_ptr() as *const _,
            WAITQ.key.get(),
        );
        let data = GlobalData {
            handles: KVec::new(),
            named: KVec::new(),
            views: KVec::new(),
            dead_tids: KVec::new(),
            dead_pids: KVec::new(),
        };
        ptr::write((*GLOBAL.data.get()).as_mut_ptr(), data);
    }
}

// ---------------------------------------------------------------------------
// Handle table operations
// ---------------------------------------------------------------------------
pub fn alloc_handle(tgid: i32, obj: Arc<Object>) -> Result<u64, u32> {
    let mut next = 0x100u64;
    {
        let _guard = global_lock();
        let data = unsafe { global_data() };
        for e in data.handles.iter() {
            if e.tgid == tgid && e.obj.is_some() && e.handle >= next {
                next = e.handle + 4;
            }
        }
        if data
            .handles
            .push(
                HandleEntry {
                    tgid,
                    handle: next,
                    obj: Some(obj),
                },
                GF
            )
            .is_err()
        {
            return Err(STATUS_NO_MEMORY);
        }
    }
    Ok(next)
}

pub fn insert_handle(tgid: i32, handle: u64, obj: Arc<Object>) -> Result<(), u32> {
    if handle == 0 || handle == CURRENT_PROCESS_HANDLE || handle == CURRENT_THREAD_HANDLE {
        return Err(STATUS_INVALID_HANDLE);
    }
    let _guard = global_lock();
    let data = unsafe { global_data() };
    for e in data.handles.iter() {
        if e.tgid == tgid && e.handle == handle && e.obj.is_some() {
            return Err(STATUS_OBJECT_NAME_COLLISION);
        }
    }
    if data
        .handles
        .push(
            HandleEntry {
                tgid,
                handle,
                obj: Some(obj),
            },
            GF,
        )
        .is_err()
    {
        return Err(STATUS_NO_MEMORY);
    }
    Ok(())
}

pub fn lookup_handle(tgid: i32, handle: u64) -> Result<Arc<Object>, u32> {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    for e in data.handles.iter() {
        if e.tgid == tgid && e.handle == handle {
            if let Some(o) = &e.obj {
                return Ok(o.clone());
            }
        }
    }
    Err(STATUS_INVALID_HANDLE)
}

// Remove a handle; the returned Arc is owned by the caller and dropped
// outside the global lock.
fn arc_ptr(a: &Arc<Object>) -> *const Object {
    &**a as *const Object
}

pub fn remove_handle(tgid: i32, handle: u64) -> Result<Arc<Object>, u32> {
    let removed: Option<Arc<Object>>;
    let mut named_to_drop: Option<Arc<Object>> = None;
    {
        let _guard = global_lock();
        let data = unsafe { global_data() };
        let mut taken: Option<Arc<Object>> = None;
        let mut target_ptr: *const Object = ptr::null();
        for e in data.handles.iter_mut() {
            if e.tgid == tgid && e.handle == handle {
                if let Some(o) = e.obj.take() {
                    target_ptr = arc_ptr(&o);
                    taken = Some(o);
                }
                break;
            }
        }
        if taken.is_none() {
            return Err(STATUS_INVALID_HANDLE);
        }
        // Check if any handle elsewhere still refers to this object.
        let mut still_used = false;
        for e in data.handles.iter() {
            if let Some(o) = &e.obj {
                if arc_ptr(o) == target_ptr {
                    still_used = true;
                    break;
                }
            }
        }
        if !still_used {
            for n in data.named.iter_mut() {
                if let Some(o) = &n.obj {
                    if arc_ptr(o) == target_ptr {
                        named_to_drop = n.obj.take();
                        break;
                    }
                }
            }
        }
        removed = taken;
    }
    drop(named_to_drop);
    match removed {
        Some(o) => Ok(o),
        None => Err(STATUS_INVALID_HANDLE),
    }
}

pub fn close_handle(tgid: i32, handle: u64) -> u32 {
    match remove_handle(tgid, handle) {
        Ok(obj) => {
            if let Object::Mutant(m) = &*obj {
                m.abandon();
            }
            drop(obj);
            STATUS_SUCCESS
        }
        Err(e) => e,
    }
}

pub fn count_handles(tgid: i32) -> usize {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    let mut n = 0;
    for e in data.handles.iter() {
        if e.tgid == tgid && e.obj.is_some() {
            n += 1;
        }
    }
    n
}

// ---------------------------------------------------------------------------
// Named objects
// ---------------------------------------------------------------------------
pub fn normalize_object_name(raw: &[u8]) -> KVec<u8> {
    let mut s = raw;
    if s.starts_with(b"\\??\\") || s.starts_with(b"\\\\?\\") {
        s = &s[4..];
    }
    let mut lower = KVec::new();
    for b in s.iter() {
        let c = if *b >= b'A' && *b <= b'Z' { *b + 32 } else { *b };
        let _ = lower.push(c, GF);
    }
    let marker = b"\\basenamedobjects\\";
    let l = lower.as_slice();
    if l.len() >= marker.len() {
        for i in 0..=(l.len() - marker.len()) {
            if &l[i..i + marker.len()] == marker {
                let mut out = KVec::new();
                for b in l[i + marker.len()..].iter() {
                    let _ = out.push(*b, GF);
                }
                return out;
            }
        }
    }
    lower
}

pub fn register_named(name: KVec<u8>, obj: Arc<Object>) -> Result<(), u32> {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    for n in data.named.iter() {
        if n.obj.is_some() && n.name.as_slice() == name.as_slice() {
            return Err(STATUS_OBJECT_NAME_COLLISION);
        }
    }
    if data
        .named
        .push(
            NamedEntry {
                name,
                obj: Some(obj),
            },
            GF,
        )
        .is_err()
    {
        return Err(STATUS_NO_MEMORY);
    }
    Ok(())
}

pub fn lookup_named(name: &[u8]) -> Option<Arc<Object>> {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    for n in data.named.iter() {
        if n.name.as_slice() == name {
            if let Some(o) = &n.obj {
                return Some(o.clone());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Mapped view tracking and dead task tracking
// ---------------------------------------------------------------------------
pub fn add_view(tgid: i32, base: u64, size: u64) -> Result<(), u32> {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    if data
        .views
        .push(ViewEntry { tgid, base, size }, GF)
        .is_err()
    {
        return Err(STATUS_NO_MEMORY);
    }
    Ok(())
}

pub fn take_view(tgid: i32, base: u64) -> Option<u64> {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    for v in data.views.iter_mut() {
        if v.tgid == tgid && v.base == base && v.size != 0 {
            let s = v.size;
            v.size = 0;
            return Some(s);
        }
    }
    None
}

pub fn mark_dead(tgid: i32, tid: i32) {
    {
        let _guard = global_lock();
        let data = unsafe { global_data() };
        let _ = data.dead_tids.push(tid, GF);
        if tgid == tid {
            let _ = data.dead_pids.push(tgid, GF);
        }
    }
    wake_all();
}

pub fn is_thread_dead(tid: i32) -> bool {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    for t in data.dead_tids.iter() {
        if *t == tid {
            return true;
        }
    }
    false
}

pub fn is_process_dead(pid: i32) -> bool {
    let _guard = global_lock();
    let data = unsafe { global_data() };
    for p in data.dead_pids.iter() {
        if *p == pid {
            return true;
        }
    }
    false
}

pub fn process_cleanup(tgid: i32) {
    let mut drop_objs: KVec<Arc<Object>> = KVec::new();
    {
        let _guard = global_lock();
        let data = unsafe { global_data() };
        for e in data.handles.iter_mut() {
            if e.tgid == tgid && e.obj.is_some() {
                if let Some(o) = e.obj.take() {
                    let _ = drop_objs.push(o, GF);
                }
            }
        }
        for v in data.views.iter_mut() {
            if v.tgid == tgid {
                v.size = 0;
            }
        }
        // Named objects with no remaining handle are removed.
        for n in data.named.iter_mut() {
            if let Some(o) = &n.obj {
                let p = arc_ptr(o);
                let mut used = false;
                for e in data.handles.iter() {
                    if let Some(h) = &e.obj {
                        if arc_ptr(h) == p {
                            used = true;
                            break;
                        }
                    }
                }
                if !used {
                    let _ = n.obj.take();
                }
            }
        }
    }
    for o in drop_objs {
        drop(o);
    }
}

// ---------------------------------------------------------------------------
// Waiting
// ---------------------------------------------------------------------------
pub enum WaitOutcome {
    Object,
    Timeout,
    Alerted,
}

const MAX_SCHEDULE_TIMEOUT: isize = isize::MAX;
const NT_EPOCH_DIFF_SECS: i64 = 11_644_473_600;

fn timeout_to_jiffies(timeout_100ns: i64) -> Option<i64> {
    if timeout_100ns == 0 {
        return Some(0);
    }
    let delta: i64;
    if timeout_100ns < 0 {
        delta = timeout_100ns.saturating_neg();
    } else {
        let now_sec = unsafe { bindings::ktime_get_real_seconds() };
        let now = now_sec
            .saturating_add(NT_EPOCH_DIFF_SECS)
            .saturating_mul(10_000_000);
        let diff = timeout_100ns.saturating_sub(now);
        if diff <= 0 {
            return Some(0);
        }
        delta = diff;
    }
    let ms = ((delta as i128 + 9_999) / 10_000).min(u32::MAX as i128) as u32;
    if ms == 0 {
        return Some(1);
    }
    let j = unsafe { bindings::__msecs_to_jiffies(ms) } as i64;
    if j <= 0 {
        Some(1)
    } else {
        Some(j)
    }
}

pub fn wait_until<F: FnMut() -> bool>(
    mut pred: F,
    timeout_100ns: Option<i64>,
    alertable: bool,
) -> WaitOutcome {
    if pred() {
        return WaitOutcome::Object;
    }
    let mut remaining: isize = match timeout_100ns {
        None => MAX_SCHEDULE_TIMEOUT,
        Some(t) => match timeout_to_jiffies(t) {
            Some(0) | None => return WaitOutcome::Timeout,
            Some(j) => j as isize,
        },
    };
    let q = waitq_ptr();
    let mut entry: bindings::wait_queue_entry = unsafe { core::mem::zeroed() };
    unsafe {
        bindings::init_wait_entry(&mut entry, 0);
    }
    entry.private = current_task_raw() as *mut c_void;
    entry.func = Some(bindings::autoremove_wake_function);
    let state = if alertable {
        bindings::TASK_INTERRUPTIBLE as i32
    } else {
        bindings::TASK_UNINTERRUPTIBLE as i32
    };
    loop {
        unsafe {
            bindings::prepare_to_wait_event(q, &mut entry, state);
        }
        if pred() {
            unsafe {
                bindings::finish_wait(q, &mut entry);
            }
            return WaitOutcome::Object;
        }
        if alertable && current!().signal_pending() {
            unsafe {
                bindings::finish_wait(q, &mut entry);
            }
            return WaitOutcome::Alerted;
        }
        if remaining == MAX_SCHEDULE_TIMEOUT {
            unsafe {
                let _ = bindings::schedule_timeout(MAX_SCHEDULE_TIMEOUT);
            }
        } else {
            let left = unsafe { bindings::schedule_timeout(remaining) };
            remaining = left;
            if left <= 0 {
                unsafe {
                    bindings::finish_wait(q, &mut entry);
                }
                if pred() {
                    return WaitOutcome::Object;
                }
                return WaitOutcome::Timeout;
            }
        }
        if alertable && current!().signal_pending() {
            unsafe {
                bindings::finish_wait(q, &mut entry);
            }
            return WaitOutcome::Alerted;
        }
    }
}

// Non-consuming readiness check for one object.
pub fn is_object_ready(obj: &Object) -> bool {
    match obj {
        Object::Event(ev) => ev.is_signaled(),
        Object::Mutant(m) => m.is_owned_by(current_tid()) || m.is_free(),
        Object::Semaphore(s) => s.is_ready(),
        Object::Thread(t) => is_thread_dead(t.tid),
        Object::Process(p) => is_process_dead(p.pid),
        _ => false,
    }
}

// Consuming acquire for one object.
pub fn acquire_object(obj: &Object) -> Option<u32> {
    match obj {
        Object::Event(ev) => {
            if ev.consume() {
                Some(STATUS_SUCCESS)
            } else {
                None
            }
        }
        Object::Mutant(m) => match m.try_acquire(current_tid()) {
            Some(true) => Some(STATUS_ABANDONED_WAIT_0),
            Some(false) => Some(STATUS_SUCCESS),
            None => None,
        },
        Object::Semaphore(s) => {
            if s.try_acquire() {
                Some(STATUS_SUCCESS)
            } else {
                None
            }
        }
        Object::Thread(t) => {
            if is_thread_dead(t.tid) {
                Some(STATUS_SUCCESS)
            } else {
                None
            }
        }
        Object::Process(p) => {
            if is_process_dead(p.pid) {
                Some(STATUS_SUCCESS)
            } else {
                None
            }
        }
        _ => None,
    }
}
