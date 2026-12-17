// SPDX-License-Identifier: GPL-2.0
//
// Windows NT numbers, status codes and structures used by the EmberKen
// Windows NT kernel layer.  Numbers follow the published x64 system call
// table for Windows 10 22H2 (NT 10.0) and the structures follow the
// Windows x64 ABI layouts.

use kernel::bindings;
use kernel::ffi::c_void;

// ---------------------------------------------------------------------------
// Published NT x64 syscall numbers (Windows 10 22H2)
// ---------------------------------------------------------------------------
pub const NT_WAIT_FOR_SINGLE_OBJECT: u32 = 0x04;
pub const NT_READ_FILE: u32 = 0x06;
pub const NT_WRITE_FILE: u32 = 0x08;
pub const NT_RELEASE_SEMAPHORE: u32 = 0x0a;
pub const NT_SET_EVENT: u32 = 0x0e;
pub const NT_CLOSE: u32 = 0x0f;
pub const NT_QUERY_OBJECT: u32 = 0x10;
pub const NT_QUERY_INFORMATION_FILE: u32 = 0x11;
pub const NT_ALLOCATE_VIRTUAL_MEMORY: u32 = 0x18;
pub const NT_QUERY_INFORMATION_PROCESS: u32 = 0x19;
pub const NT_SET_INFORMATION_PROCESS: u32 = 0x1c;
pub const NT_FREE_VIRTUAL_MEMORY: u32 = 0x1e;
pub const NT_RELEASE_MUTANT: u32 = 0x20;
pub const NT_QUERY_VIRTUAL_MEMORY: u32 = 0x23;
pub const NT_QUERY_INFORMATION_THREAD: u32 = 0x25;
pub const NT_SET_INFORMATION_THREAD: u32 = 0x0d;
pub const NT_OPEN_PROCESS: u32 = 0x26;
pub const NT_SET_INFORMATION_FILE: u32 = 0x27;
pub const NT_MAP_VIEW_OF_SECTION: u32 = 0x28;
pub const NT_UNMAP_VIEW_OF_SECTION: u32 = 0x2a;
pub const NT_TERMINATE_PROCESS: u32 = 0x2c;
pub const NT_QUERY_PERFORMANCE_COUNTER: u32 = 0x31;
pub const NT_OPEN_FILE: u32 = 0x33;
pub const NT_DELAY_EXECUTION: u32 = 0x34;
pub const NT_QUERY_SYSTEM_INFORMATION: u32 = 0x36;
pub const NT_OPEN_SECTION: u32 = 0x37;
pub const NT_WRITE_VIRTUAL_MEMORY: u32 = 0x3a;
pub const NT_DUPLICATE_OBJECT: u32 = 0x3c;
pub const NT_CLEAR_EVENT: u32 = 0x3e;
pub const NT_READ_VIRTUAL_MEMORY: u32 = 0x3f;
pub const NT_OPEN_EVENT: u32 = 0x40;
pub const NT_CONTINUE: u32 = 0x43;
pub const NT_YIELD_EXECUTION: u32 = 0x46;
pub const NT_CREATE_EVENT: u32 = 0x48;
pub const NT_CREATE_SECTION: u32 = 0x4a;
pub const NT_FLUSH_BUFFERS_FILE: u32 = 0x4b;
pub const NT_CREATE_PROCESS_EX: u32 = 0x4d;
pub const NT_CREATE_THREAD: u32 = 0x4e;
pub const NT_PROTECT_VIRTUAL_MEMORY: u32 = 0x50;
pub const NT_QUERY_SECTION: u32 = 0x51;
pub const NT_RESUME_THREAD: u32 = 0x52;
pub const NT_TERMINATE_THREAD: u32 = 0x53;
pub const NT_CREATE_FILE: u32 = 0x55;
pub const NT_WAIT_FOR_MULTIPLE_OBJECTS: u32 = 0x5b;
pub const NT_CREATE_MUTANT: u32 = 0xb4;
pub const NT_CREATE_PROCESS: u32 = 0xba;
pub const NT_CREATE_SEMAPHORE: u32 = 0xc0;
pub const NT_CREATE_THREAD_EX: u32 = 0xc2;
pub const NT_CREATE_USER_PROCESS: u32 = 0xc9;
pub const NT_GET_CONTEXT_THREAD: u32 = 0xf3;
pub const NT_OPEN_MUTANT: u32 = 0x125;
pub const NT_OPEN_SEMAPHORE: u32 = 0x12c;
pub const NT_OPEN_THREAD: u32 = 0x12f;
pub const NT_RAISE_EXCEPTION: u32 = 0x168;
pub const NT_RAISE_HARD_ERROR: u32 = 0x169;
pub const NT_RESET_EVENT: u32 = 0x17a;
pub const NT_SET_CONTEXT_THREAD: u32 = 0x18d;
pub const NT_SUSPEND_THREAD: u32 = 0x1be;

// ---------------------------------------------------------------------------
// NT status codes
// ---------------------------------------------------------------------------
pub const STATUS_SUCCESS: u32 = 0x0000_0000;
pub const STATUS_ABANDONED_WAIT_0: u32 = 0x0000_0080;
pub const STATUS_USER_APC: u32 = 0x0000_00c0;
pub const STATUS_ALERTED: u32 = 0x0000_0101;
pub const STATUS_TIMEOUT: u32 = 0x0000_0102;
pub const STATUS_PENDING: u32 = 0x0000_0103;
pub const STATUS_OBJECT_NAME_EXISTS: u32 = 0x4000_0000;
pub const STATUS_NOT_IMPLEMENTED: u32 = 0xc000_0002;
pub const STATUS_INVALID_INFO_CLASS: u32 = 0xc000_0003;
pub const STATUS_INFO_LENGTH_MISMATCH: u32 = 0xc000_0004;
pub const STATUS_ACCESS_VIOLATION: u32 = 0xc000_0005;
pub const STATUS_INVALID_HANDLE: u32 = 0xc000_0008;
pub const STATUS_INVALID_CID: u32 = 0xc000_000b;
pub const STATUS_INVALID_PARAMETER: u32 = 0xc000_000d;
pub const STATUS_NO_SUCH_FILE: u32 = 0xc000_000f;
pub const STATUS_INVALID_DEVICE_REQUEST: u32 = 0xc000_0010;
pub const STATUS_END_OF_FILE: u32 = 0xc000_0011;
pub const STATUS_NO_MEMORY: u32 = 0xc000_0017;
pub const STATUS_CONFLICTING_ADDRESSES: u32 = 0xc000_0018;
pub const STATUS_NOT_MAPPED_VIEW: u32 = 0xc000_0019;
pub const STATUS_INVALID_VIEW_SIZE: u32 = 0xc000_001f;
pub const STATUS_ACCESS_DENIED: u32 = 0xc000_0022;
pub const STATUS_BUFFER_TOO_SMALL: u32 = 0xc000_0023;
pub const STATUS_OBJECT_NAME_NOT_FOUND: u32 = 0xc000_0034;
pub const STATUS_OBJECT_NAME_COLLISION: u32 = 0xc000_0035;
pub const STATUS_OBJECT_NAME_INVALID: u32 = 0xc000_0033;
pub const STATUS_OBJECT_TYPE_MISMATCH: u32 = 0xc000_0024;
pub const STATUS_OBJECT_PATH_NOT_FOUND: u32 = 0xc000_003a;
pub const STATUS_SECTION_TOO_BIG: u32 = 0xc000_0040;
pub const STATUS_SHARING_VIOLATION: u32 = 0xc000_0043;
pub const STATUS_INVALID_PAGE_PROTECTION: u32 = 0xc000_0045;
pub const STATUS_MUTANT_NOT_OWNED: u32 = 0xc000_0046;
pub const STATUS_SEMAPHORE_LIMIT_EXCEEDED: u32 = 0xc000_0047;
pub const STATUS_SECTION_NOT_IMAGE: u32 = 0xc000_0049;
pub const STATUS_THREAD_IS_TERMINATING: u32 = 0xc000_004b;
pub const STATUS_DELETE_PENDING: u32 = 0xc000_0056;
pub const STATUS_FILE_IS_A_DIRECTORY: u32 = 0xc000_00ba;
pub const STATUS_NOT_SUPPORTED: u32 = 0xc000_00bb;
pub const STATUS_NOT_A_DIRECTORY: u32 = 0xc000_0103;
pub const STATUS_PROCESS_IS_TERMINATING: u32 = 0xc000_010a;
pub const STATUS_INVALID_ADDRESS: u32 = 0xc000_0141;
pub const STATUS_NOT_FOUND: u32 = 0xc000_0225;

// ---------------------------------------------------------------------------
// Access masks, object flags, file and mapping constants
// ---------------------------------------------------------------------------
pub const PROCESS_TERMINATE: u32 = 0x0001;
pub const PROCESS_DUP_HANDLE: u32 = 0x0040;
pub const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
pub const PROCESS_ALL_ACCESS: u32 = 0x1f_0fff;

pub const DUPLICATE_CLOSE_SOURCE: u32 = 0x0000_0001;
pub const DUPLICATE_SAME_ACCESS: u32 = 0x0000_0002;

pub const FILE_READ_DATA: u32 = 0x0000_0001;
pub const FILE_WRITE_DATA: u32 = 0x0000_0002;
pub const FILE_APPEND_DATA: u32 = 0x0000_0004;
pub const FILE_READ_ATTRIBUTES: u32 = 0x0080;
pub const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
pub const SYNCHRONIZE: u32 = 0x0010_0000;

pub const OBJ_CASE_INSENSITIVE: u32 = 0x0000_0040;

pub const FILE_SUPERSEDE: u32 = 0x0000_0000;
pub const FILE_OPEN: u32 = 0x0000_0001;
pub const FILE_CREATE: u32 = 0x0000_0002;
pub const FILE_OPEN_IF: u32 = 0x0000_0003;
pub const FILE_OVERWRITE: u32 = 0x0000_0004;
pub const FILE_OVERWRITE_IF: u32 = 0x0000_0005;

pub const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
pub const FILE_NON_DIRECTORY_FILE: u32 = 0x0000_0040;
pub const FILE_SYNCHRONOUS_IO_ALERT: u32 = 0x0000_0010;
pub const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x0000_0020;
pub const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
pub const FILE_DELETE_ON_CLOSE: u32 = 0x0000_1000;

pub const FILE_SUPERSEDED: u64 = 0;
pub const FILE_OPENED: u64 = 1;
pub const FILE_CREATED: u64 = 2;
pub const FILE_OVERWRITTEN: u64 = 3;
pub const FILE_EXISTS: u64 = 4;
pub const FILE_DOES_NOT_EXIST: u64 = 5;

pub const FILE_STANDARD_INFORMATION_CLASS: u32 = 5;
pub const FILE_POSITION_INFORMATION_CLASS: u32 = 14;
pub const FILE_END_OF_FILE_INFORMATION_CLASS: u32 = 20;

pub const SEC_IMAGE: u32 = 0x0100_0000;
pub const SEC_COMMIT: u32 = 0x0800_0000;
pub const SEC_RESERVE: u32 = 0x0400_0000;

pub const PAGE_NOACCESS: u32 = 0x01;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_WRITECOPY: u32 = 0x08;
pub const PAGE_EXECUTE: u32 = 0x10;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;

pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_DECOMMIT: u32 = 0x4000;
pub const MEM_RELEASE: u32 = 0x8000;

pub const EVENT_NOTIFICATION: u32 = 0;
pub const EVENT_SYNCHRONIZATION: u32 = 1;

pub const CREATE_SUSPENDED: u32 = 0x0000_0004;

pub const PROCESS_BASIC_INFORMATION_CLASS: u32 = 0;
pub const PROCESS_HANDLE_COUNT_CLASS: u32 = 20;

pub const THREAD_BASIC_INFORMATION_CLASS: u32 = 0;
pub const THREAD_QUERY_WIN32_START_ADDRESS_CLASS: u32 = 9;

pub const SECTION_BASIC_INFORMATION_CLASS: u32 = 0;

pub const CONTEXT_AMD64: u32 = 0x0010_0000;
pub const CONTEXT_CONTROL: u32 = CONTEXT_AMD64 | 0x1;
pub const CONTEXT_INTEGER: u32 = CONTEXT_AMD64 | 0x2;
pub const CONTEXT_SEGMENTS: u32 = CONTEXT_AMD64 | 0x4;
pub const CONTEXT_FLOATING_POINT: u32 = CONTEXT_AMD64 | 0x8;
pub const CONTEXT_DEBUG_REGISTERS: u32 = CONTEXT_AMD64 | 0x10;
pub const CONTEXT_FULL: u32 =
    CONTEXT_CONTROL | CONTEXT_INTEGER | CONTEXT_FLOATING_POINT;

// ---------------------------------------------------------------------------
// ABI structures
// ---------------------------------------------------------------------------
#[repr(C)]
#[derive(Copy, Clone)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub _pad: u32,
    pub buffer: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ObjectAttributes {
    pub length: u32,
    pub _pad: u32,
    pub root_directory: u64,
    pub object_name: u64,
    pub attributes: u32,
    pub _pad2: u32,
    pub security_descriptor: u64,
    pub security_quality_of_service: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct IoStatusBlock {
    pub status_or_pointer: u64,
    pub information: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ClientId {
    pub unique_process: u64,
    pub unique_thread: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct FileStandardInformation {
    pub allocation_size: i64,
    pub end_of_file: i64,
    pub number_of_links: u32,
    pub delete_pending: u8,
    pub directory: u8,
    pub _pad: [u8; 2],
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct FilePositionInformation {
    pub current_byte_offset: i64,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ProcessBasicInformation {
    pub exit_status: u32,
    pub _pad: u32,
    pub peb_base_address: u64,
    pub affinity_mask: u64,
    pub base_priority: i32,
    pub _pad2: u32,
    pub unique_process_id: u64,
    pub inherited_from_unique_process_id: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ThreadBasicInformation {
    pub exit_status: u32,
    pub _pad: u32,
    pub teb_base_address: u64,
    pub client_id: ClientId,
    pub affinity_mask: u64,
    pub priority: i32,
    pub base_priority: i32,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct SectionBasicInformation {
    pub base_address: u64,
    pub attributes: u32,
    pub _pad: u32,
    pub size: u64,
}

#[repr(C, align(16))]
#[derive(Copy, Clone)]
pub struct Context {
    pub p1_home: u64,
    pub p2_home: u64,
    pub p3_home: u64,
    pub p4_home: u64,
    pub p5_home: u64,
    pub p6_home: u64,
    pub context_flags: u32,
    pub mxcsr: u32,
    pub seg_cs: u16,
    pub seg_ds: u16,
    pub seg_es: u16,
    pub seg_fs: u16,
    pub seg_gs: u16,
    pub seg_ss: u16,
    pub eflags: u32,
    pub dr0: u64,
    pub dr1: u64,
    pub dr2: u64,
    pub dr3: u64,
    pub dr6: u64,
    pub dr7: u64,
    pub rax: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rbx: u64,
    pub rsp: u64,
    pub rbp: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub flt_save: [u8; 512],
    pub vector_register: [[u64; 2]; 26],
    pub vector_control: u64,
    pub debug_control: u64,
    pub last_branch_to_rip: u64,
    pub last_branch_from_rip: u64,
    pub last_exception_to_rip: u64,
    pub last_exception_from_rip: u64,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ExceptionRecord {
    pub exception_code: u32,
    pub exception_flags: u32,
    pub exception_record: u64,
    pub exception_address: u64,
    pub number_parameters: u32,
    pub _pad: u32,
    pub exception_information: [u64; 15],
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ExceptionPointers {
    pub exception_record: u64,
    pub context_record: u64,
}

// GFP_KERNEL allocation flags for kernel heap objects.
pub const GF: kernel::alloc::Flags = kernel::alloc::flags::GFP_KERNEL;

// ---------------------------------------------------------------------------
// User memory access helpers
// ---------------------------------------------------------------------------
#[inline]
pub fn is_user_ptr(ptr: u64) -> bool {
    ptr != 0
}

#[inline]
pub unsafe fn copy_from_user_bytes(dst: *mut u8, src: u64, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    if src == 0 || dst.is_null() {
        return false;
    }
    unsafe {
        bindings::_copy_from_user(dst as *mut c_void, src as *const c_void, len) == 0
    }
}

#[inline]
pub unsafe fn copy_to_user_bytes(dst: u64, src: *const u8, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    if dst == 0 || src.is_null() {
        return false;
    }
    unsafe {
        bindings::_copy_to_user(dst as *mut c_void, src as *const c_void, len) == 0
    }
}

pub unsafe fn read_user<T: Copy>(ptr: u64) -> Option<T> {
    if ptr == 0 {
        return None;
    }
    let mut val = core::mem::MaybeUninit::<T>::zeroed();
    let ok = unsafe {
        copy_from_user_bytes(val.as_mut_ptr() as *mut u8, ptr, core::mem::size_of::<T>())
    };
    if ok {
        Some(unsafe { val.assume_init() })
    } else {
        None
    }
}

pub unsafe fn write_user<T: Copy>(ptr: u64, val: &T) -> bool {
    unsafe { copy_to_user_bytes(ptr, val as *const T as *const u8, core::mem::size_of::<T>()) }
}

pub unsafe fn read_u32_user(ptr: u64) -> Option<u32> {
    unsafe { read_user::<u32>(ptr) }
}

pub unsafe fn read_u64_user(ptr: u64) -> Option<u64> {
    unsafe { read_user::<u64>(ptr) }
}

pub unsafe fn write_u32_user(ptr: u64, val: u32) -> bool {
    unsafe { write_user::<u32>(ptr, &val) }
}

pub unsafe fn write_u64_user(ptr: u64, val: u64) -> bool {
    unsafe { write_user::<u64>(ptr, &val) }
}

pub unsafe fn read_usize_user(ptr: u64) -> Option<u64> {
    unsafe { read_u64_user(ptr) }
}

pub unsafe fn write_io_status(iosb: u64, status: u32, information: u64) -> bool {
    if iosb == 0 {
        return true;
    }
    let val = IoStatusBlock {
        status_or_pointer: status as u64,
        information,
    };
    unsafe { write_user::<IoStatusBlock>(iosb, &val) }
}
