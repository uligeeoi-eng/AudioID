//! Raw file-descriptor helpers (02 §1: `unsafe` is allowed here and in `index::mmap` only).

#![allow(unsafe_code)]

use std::fs::File;
use std::io;

/// Takes ownership of `fd` (it is closed when the `File` drops). Used for descriptors that
/// `HostCallbacks.openFd` hands to Rust.
///
/// # Safety
/// `fd` must be a valid, open descriptor that nothing else will close.
pub unsafe fn file_from_owned_fd(fd: i32) -> File {
    use std::os::fd::FromRawFd;
    // SAFETY: guaranteed by the caller.
    unsafe { File::from_raw_fd(fd) }
}

/// Duplicates `fd` and returns an owned `File`; the original stays open and owned by the caller.
/// Used for `*_to_fd` / `*_from_fd` commands, so a Kotlin-side `close()` never causes a double close.
pub fn file_from_borrowed_fd(fd: i32) -> io::Result<File> {
    use std::os::fd::{BorrowedFd, OwnedFd};
    if fd < 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "negative fd"));
    }
    // SAFETY: the caller of the command guarantees the descriptor is open for the whole call;
    // `try_clone_to_owned` (dup) fails cleanly with EBADF otherwise.
    let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
    let owned: OwnedFd = borrowed.try_clone_to_owned()?;
    Ok(File::from(owned))
}

/// Free bytes on the filesystem holding `path` (`statvfs`); `None` where it cannot be determined.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // f_bavail/f_frsize are u32 on the 32-bit ABI (armeabi-v7a)
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `c` is a valid NUL-terminated path and `st` is valid writable memory for one `statvfs`.
    let rc = unsafe { libc::statvfs(c.as_ptr(), st.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: statvfs returned 0, so the struct is initialised.
    let st = unsafe { st.assume_init() };
    Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

#[cfg(not(unix))]
pub fn free_space(_path: &std::path::Path) -> Option<u64> {
    None
}
