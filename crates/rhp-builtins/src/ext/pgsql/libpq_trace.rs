//! The stdio file libpq traces a connection to (pg_trace).

use std::cell::Cell;
use std::ffi::CString;
use std::os::fd::{IntoRawFd, OwnedFd};
use std::ptr;

/// A `FILE *` this owns, or NULL.
pub(super) struct Trace(Cell<*mut libc::FILE>);

impl Default for Trace {
    fn default() -> Trace {
        Trace(Cell::new(ptr::null_mut()))
    }
}

impl Trace {
    /// `fdopen`: the file the connection traces to from now on.
    pub(super) fn open(&self, fd: OwnedFd, mode: &[u8]) -> Option<*mut libc::FILE> {
        let mode = CString::new(mode).ok()?;
        let fd = fd.into_raw_fd();
        let file = unsafe { libc::fdopen(fd, mode.as_ptr()) };
        if file.is_null() {
            unsafe { libc::close(fd) };
            return None;
        }
        Some(file)
    }

    /// A file for a trace nobody can see.
    pub(super) fn open_null(&self) -> Option<*mut libc::FILE> {
        let file = unsafe { libc::fopen(c"/dev/null".as_ptr(), c"w".as_ptr()) };
        (!file.is_null()).then_some(file)
    }

    /// Takes `file`; the one before is closed (libpq must not write to it
    /// any more).
    pub(super) fn set(&self, file: *mut libc::FILE) {
        self.close();
        self.0.set(file);
    }

    pub(super) fn close(&self) {
        let file = self.0.replace(ptr::null_mut());
        if !file.is_null() {
            unsafe { libc::fclose(file) };
        }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        self.close();
    }
}
