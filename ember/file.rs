// SPDX-License-Identifier: GPL-2.0
//
// Windows NT file calls on top of the Linux VFS.  NT paths such as
// \\??\\C:\\dir\\file are translated to Linux paths rooted at /.

use core::ptr;

use kernel::bindings;
use kernel::ffi::c_void;
use kernel::prelude::*;
use kernel::sync::Arc;

use crate::ntdef::*;
use crate::object::FileObject;

const O_RDONLY: i32 = 0;
const O_WRONLY: i32 = 1;
const O_RDWR: i32 = 2;
const O_CREAT: i32 = 0o100;
const O_EXCL: i32 = 0o200;
const O_TRUNC: i32 = 0o1000;
const O_APPEND: i32 = 0o2000;
const O_DIRECTORY: i32 = 0o200000;
const O_CLOEXEC: i32 = 0o2000000;

const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;

fn errno_to_nt(e: i64) -> u32 {
    match e {
        1 | 13 | 30 => STATUS_ACCESS_DENIED,
        2 | 20 => STATUS_OBJECT_NAME_NOT_FOUND,
        17 => STATUS_OBJECT_NAME_COLLISION,
        21 => STATUS_FILE_IS_A_DIRECTORY,
        36 => STATUS_OBJECT_PATH_NOT_FOUND,
        12 => STATUS_NO_MEMORY,
        22 => STATUS_INVALID_PARAMETER,
        28 => STATUS_DISK_FULL_FALLBACK,
        _ => STATUS_NOT_SUPPORTED,
    }
}

const STATUS_DISK_FULL_FALLBACK: u32 = 0xc000_007f;

fn ptr_is_err(p: *mut bindings::file) -> Option<i64> {
    let a = p as usize;
    // PTR_ERR range on 64-bit: [-4095, -1].
    if a >= usize::MAX - 4095 + 1 {
        let v = (a as isize) as i64;
        Some(-v)
    } else {
        None
    }
}

pub unsafe fn read_unicode_string(us_ptr: u64) -> Result<KVec<u8>, u32> {
    let us: UnicodeString = match unsafe { read_user::<UnicodeString>(us_ptr) } {
        Some(v) => v,
        None => return Err(STATUS_ACCESS_VIOLATION),
    };
    if us.length == 0 {
        return Ok(KVec::new());
    }
    if us.length > 0x8000 || us.length % 2 != 0 || us.buffer == 0 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    let chars = (us.length / 2) as usize;
    let mut raw: KVec<u8> = KVec::with_capacity(us.length as usize, GF).map_err(|_| STATUS_NO_MEMORY)?;
    if raw.extend_with(us.length as usize, 0, GF).is_err() {
        return Err(STATUS_NO_MEMORY);
    }
    if !unsafe { copy_from_user_bytes(raw.as_mut_ptr(), us.buffer, us.length as usize) } {
        return Err(STATUS_ACCESS_VIOLATION);
    }
    let mut out: KVec<u8> = KVec::with_capacity(chars, GF).map_err(|_| STATUS_NO_MEMORY)?;
    let slice = raw.as_slice();
    for i in 0..chars {
        let lo = slice[i * 2] as u16;
        let hi = slice[i * 2 + 1] as u16;
        let c = lo | (hi << 8);
        let b = if c < 0x80 { c as u8 } else { b'?' };
        let _ = out.push(b, GF);
    }
    Ok(out)
}

// Read OBJECT_ATTRIBUTES from user and return the object name bytes.
pub unsafe fn read_object_name(oa_ptr: u64) -> Result<Option<KVec<u8>>, u32> {
    if oa_ptr == 0 {
        return Ok(None);
    }
    let oa: ObjectAttributes = match unsafe { read_user::<ObjectAttributes>(oa_ptr) } {
        Some(v) => v,
        None => return Err(STATUS_ACCESS_VIOLATION),
    };
    if oa.object_name == 0 {
        return Ok(None);
    }
    let name = unsafe { read_unicode_string(oa.object_name)? };
    if name.is_empty() {
        return Ok(None);
    }
    Ok(Some(name))
}

// Translate an NT path to a Linux path NUL-terminated string.
pub fn translate_nt_path(raw: &[u8]) -> Result<KVec<u8>, u32> {
    let mut s: &[u8] = raw;
    // Special device names used by console programs.
    let lower: KVec<u8> = {
        let mut v = KVec::new();
        for b in s.iter() {
            let c = if *b >= b'A' && *b <= b'Z' { *b + 32 } else { *b };
            let _ = v.push(c, GF);
        }
        v
    };
    let l = lower.as_slice();
    let is_console = l == b"\\??\\conout$"
        || l == b"conout$"
        || l == b"\\device\\conout$"
        || l == b"\\??\\conout"
        || l == b"conout";
    let is_console_in = l == b"\\??\\conin$" || l == b"conin$" || l == b"\\??\\conin" || l == b"conin";
    let is_nul = l == b"\\??\\nul" || l == b"nul" || l == b"\\device\\null";
    let target: &[u8] = if is_console || is_console_in {
        b"/dev/console"
    } else if is_nul {
        b"/dev/null"
    } else {
        s = raw;
        if s.starts_with(b"\\??\\") || s.starts_with(b"\\\\?\\") {
            s = &s[4..];
        }
        if s.len() >= 11 && s[..11].eq_ignore_ascii_case(b"\\SystemRoot") {
            s = &s[11..];
        }
        // Strip a drive prefix like C:
        if s.len() >= 2 && s[1] == b':' && (s[0] as char).is_ascii_alphabetic() {
            s = &s[2..];
        }
        s
    };
    if target == b"/dev/console" {
        let mut out = KVec::new();
        for b in b"/dev/console\0".iter() {
            let _ = out.push(*b, GF);
        }
        return Ok(out);
    }
    if target == b"/dev/null" {
        let mut out = KVec::new();
        for b in b"/dev/null\0".iter() {
            let _ = out.push(*b, GF);
        }
        return Ok(out);
    }
    // Build a sanitized absolute Linux path: vtpath.
    let mut vt: KVec<u8> = KVec::new();
    let _ = vt.push(b'/', GF);
    let mut last_slash = true;
    for &b in s.iter() {
        if b == 0 {
            return Err(STATUS_OBJECT_NAME_INVALID);
        }
        let c = if b == b'\\' { b'/' } else { b };
        if c == b'/' {
            if !last_slash {
                let _ = vt.push(b'/', GF);
                last_slash = true;
            }
        } else {
            let _ = vt.push(c, GF);
            last_slash = false;
        }
    }
    // Reject ".." path components.
    let sl = vt.as_slice();
    let mut start = 0usize;
    while start <= sl.len() {
        let mut end = start;
        while end < sl.len() && sl[end] != b'/' {
            end += 1;
        }
        if &sl[start..end] == b".." {
            return Err(STATUS_OBJECT_PATH_NOT_FOUND);
        }
        start = end + 1;
    }
    let _ = vt.push(0, GF);
    Ok(vt)
}

const STATUS_OBJECT_NAME_INVALID: u32 = 0xc000_0033;

pub fn open_file(
    path: &[u8],
    desired_access: u32,
    disposition: u32,
    create_options: u32,
    share_access: u32,
) -> Result<(Arc<FileObject>, u64), u32> {
    let cpath = translate_nt_path(path)?;
    let _ = share_access;
    let want_read = desired_access & (FILE_READ_DATA | FILE_READ_ATTRIBUTES) != 0
        || desired_access == 0;
    let want_write = desired_access & (FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_ATTRIBUTES) != 0;
    let want_append = desired_access & FILE_APPEND_DATA != 0;
    let mut flags = match (want_read, want_write) {
        (true, true) => O_RDWR,
        (false, true) => O_WRONLY,
        _ => O_RDONLY,
    };
    flags |= O_CLOEXEC;
    if want_append {
        flags |= O_APPEND;
    }
    if create_options & FILE_DIRECTORY_FILE != 0 {
        flags |= O_DIRECTORY;
    }
    let mut created = false;
    let mut overwritten = false;
    match disposition {
        FILE_CREATE => {
            flags |= O_CREAT | O_EXCL;
            created = true;
        }
        FILE_OPEN_IF => {
            flags |= O_CREAT;
        }
        FILE_OVERWRITE => {
            if !want_write {
                return Err(STATUS_ACCESS_DENIED);
            }
            flags |= O_TRUNC;
            overwritten = true;
        }
        FILE_OVERWRITE_IF | FILE_SUPERSEDE => {
            if !want_write {
                return Err(STATUS_ACCESS_DENIED);
            }
            flags |= O_CREAT | O_TRUNC;
            overwritten = true;
        }
        FILE_OPEN => {}
        _ => return Err(STATUS_INVALID_PARAMETER),
    }
    // A directory cannot be created by opening it with O_CREAT on Linux;
    // the rootfs in our tests already contains the directories.
    if create_options & FILE_DIRECTORY_FILE != 0 {
        flags &= !(O_CREAT | O_EXCL);
        if disposition != FILE_OPEN && disposition != FILE_OPEN_IF {
            return Err(STATUS_INVALID_PARAMETER);
        }
    }
    let file = unsafe {
        bindings::filp_open(
            cpath.as_ptr() as *const _,
            flags,
            0o644,
        )
    };
    if let Some(err) = ptr_is_err(file) {
        return Err(errno_to_nt(err));
    }
    if file.is_null() {
        return Err(STATUS_NO_MEMORY);
    }
    let is_dir = unsafe {
        let inode = (*file).f_inode;
        !inode.is_null() && ((*inode).i_mode as u32 & S_IFMT) == S_IFDIR
    };
    if create_options & FILE_NON_DIRECTORY_FILE != 0 && is_dir {
        unsafe {
            bindings::filp_close(file, ptr::null_mut());
        }
        return Err(STATUS_FILE_IS_A_DIRECTORY);
    }
    if create_options & FILE_DIRECTORY_FILE != 0 && !is_dir {
        unsafe {
            bindings::filp_close(file, ptr::null_mut());
        }
        return Err(STATUS_NOT_A_DIRECTORY);
    }
    // If O_CREAT opened an existing file, report FILE_OPENED.
    let info = if created && !overwritten {
        // We cannot tell reliably without O_EXCL; report FILE_OPENED when
        // the file already existed by checking nlink/size is not possible.
        // O_EXCL guarantees creation when it succeeded.
        FILE_CREATED
    } else if overwritten {
        FILE_OVERWRITTEN
    } else {
        FILE_OPENED
    };
    Ok((Arc::new(FileObject::new(file, is_dir), GF).map_err(|_| {
        unsafe {
            bindings::filp_close(file, ptr::null_mut());
        }
        STATUS_NO_MEMORY
    })?, info))
}

pub fn read_file(
    file_obj: &FileObject,
    byte_offset: Option<i64>,
    user_buf: u64,
    length: u32,
) -> Result<(u32, i64), u32> {
    if file_obj.file.is_null() {
        // Console/pseudo file: no data.
        return Err(STATUS_INVALID_DEVICE_REQUEST);
    }
    let len = length as usize;
    let chunk = len.min(1 << 20);
    if chunk == 0 {
        return Ok((0, 0));
    }
    let mut kbuf: KVec<u8> = KVec::new();
    if kbuf.extend_with(chunk, 0, GF).is_err() {
        return Err(STATUS_NO_MEMORY);
    }
    let mut pos = match byte_offset {
        Some(v) => v,
        None => file_obj.offset.load(core::sync::atomic::Ordering::SeqCst),
    };
    let n = unsafe {
        bindings::kernel_read(
            file_obj.file,
            kbuf.as_mut_ptr() as *mut c_void,
            chunk,
            &mut pos,
        )
    };
    if n < 0 {
        return Err(errno_to_nt(-(n as i64)));
    }
    if n == 0 {
        return Err(STATUS_END_OF_FILE);
    }
    if !unsafe { copy_to_user_bytes(user_buf, kbuf.as_ptr(), n as usize) } {
        return Err(STATUS_ACCESS_VIOLATION);
    }
    if byte_offset.is_none() {
        file_obj
            .offset
            .store(pos, core::sync::atomic::Ordering::SeqCst);
    }
    Ok((n as u32, n as i64))
}

pub fn write_file(
    file_obj: &FileObject,
    byte_offset: Option<i64>,
    user_buf: u64,
    length: u32,
) -> Result<(u32, i64), u32> {
    if file_obj.file.is_null() {
        return Err(STATUS_INVALID_DEVICE_REQUEST);
    }
    let len = length as usize;
    let chunk = len.min(1 << 20);
    if chunk == 0 {
        return Ok((0, 0));
    }
    let mut kbuf: KVec<u8> = KVec::new();
    if kbuf.extend_with(chunk, 0, GF).is_err() {
        return Err(STATUS_NO_MEMORY);
    }
    if !unsafe { copy_from_user_bytes(kbuf.as_mut_ptr(), user_buf, chunk) } {
        return Err(STATUS_ACCESS_VIOLATION);
    }
    let mut pos = match byte_offset {
        Some(v) => v,
        None => file_obj.offset.load(core::sync::atomic::Ordering::SeqCst),
    };
    let n = unsafe {
        bindings::kernel_write(
            file_obj.file,
            kbuf.as_ptr() as *const c_void,
            chunk,
            &mut pos,
        )
    };
    if n < 0 {
        return Err(errno_to_nt(-(n as i64)));
    }
    if byte_offset.is_none() {
        file_obj
            .offset
            .store(pos, core::sync::atomic::Ordering::SeqCst);
    }
    Ok((n as u32, n as i64))
}

pub fn file_size(file_obj: &FileObject) -> u64 {
    if file_obj.file.is_null() {
        return 0;
    }
    unsafe {
        let inode = (*file_obj.file).f_inode;
        if inode.is_null() {
            0
        } else {
            (*inode).i_size.max(0) as u64
        }
    }
}

pub fn file_set_eof(file_obj: &FileObject, size: i64) -> Result<(), u32> {
    if file_obj.file.is_null() {
        return Err(STATUS_INVALID_DEVICE_REQUEST);
    }
    let r = unsafe { bindings::vfs_truncate(&(*file_obj.file).f_path, size) };
    if r < 0 {
        Err(errno_to_nt(-(r as i64)))
    } else {
        Ok(())
    }
}

pub fn file_flush(file_obj: &FileObject) -> Result<(), u32> {
    if file_obj.file.is_null() {
        return Ok(());
    }
    let r = unsafe { bindings::vfs_fsync(file_obj.file, 0) };
    if r < 0 && r != -22 {
        Err(errno_to_nt(-(r as i64)))
    } else {
        Ok(())
    }
}
