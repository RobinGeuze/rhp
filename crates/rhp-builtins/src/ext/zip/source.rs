//! zip_source.c: a libzip source over a PHP string, for `addFromString()`
//! and for archives that live in a string (`openString()`).

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::rc::Rc;

use rhp_values::PhpStr;

use super::sys::{self, zip_error_t, zip_source_cmd_t, zip_source_t, zip_stat_t};
use crate::ext::libxml::ffi;

/// Where the result goes when the archive is closed (php's `zend_string
/// **dest`, the archive's `out_str`).
pub(super) type Dest = Rc<RefCell<Option<PhpStr>>>;

/// `php_zip_string_source`
struct StringSource {
    /// The current string being read from.
    in_str: PhpStr,
    in_offset: usize,
    /// The modification time returned in stat calls.
    mtime: libc::time_t,
    /// The current string being written to.
    out_str: Vec<u8>,
    out_offset: usize,
    dest: Option<Dest>,
    /// Returned when libzip asks for the last error code.
    error: zip_error_t,
}

/// ZIP_INT64_MAX
const INT64_MAX: usize = i64::MAX as usize;

/// php_zip_string_cb
unsafe extern "C" fn string_cb(
    ud: *mut c_void,
    data: *mut c_void,
    len: u64,
    cmd: zip_source_cmd_t,
) -> i64 {
    ffi::guard(-1, || {
        if cmd == sys::ZIP_SOURCE_FREE {
            // SAFETY: `ud` is the box create_string_source leaked, freed once.
            drop(unsafe { Box::from_raw(ud as *mut StringSource) });
            return 0;
        }
        // SAFETY: libzip calls a source's function one at a time, with the
        // pointer it was created with.
        let ctx = unsafe { &mut *(ud as *mut StringSource) };
        unsafe { ctx.command(data, len, cmd) }
    })
}

impl StringSource {
    fn fail(&mut self, zip_err: i32, sys_err: i32) -> i64 {
        unsafe { sys::zip_error_set(&mut self.error, zip_err, sys_err) };
        -1
    }

    /// # Safety
    /// `data` holds `len` bytes, as `cmd` reads or writes them.
    unsafe fn command(&mut self, data: *mut c_void, len: u64, cmd: zip_source_cmd_t) -> i64 {
        match cmd {
            sys::ZIP_SOURCE_SUPPORTS => unsafe { sys::rhp_zip_string_source_supports() },

            // Read ops
            sys::ZIP_SOURCE_OPEN => {
                self.in_offset = 0;
                0
            }
            sys::ZIP_SOURCE_READ => {
                let rest = self
                    .in_str
                    .as_bytes()
                    .get(self.in_offset..)
                    .unwrap_or_default();
                let n = rest.len().min(len as usize);
                if n > 0 {
                    unsafe { ptr::copy_nonoverlapping(rest.as_ptr(), data.cast::<u8>(), n) };
                    self.in_offset += n;
                }
                n as i64
            }
            sys::ZIP_SOURCE_CLOSE => 0,
            sys::ZIP_SOURCE_STAT => {
                if (len as usize) < size_of::<zip_stat_t>() {
                    return self.fail(sys::ZIP_ER_INVAL, 0);
                }
                let size = self.in_str.len() as u64;
                unsafe {
                    let st = data.cast::<zip_stat_t>();
                    sys::zip_stat_init(st);
                    let st = &mut *st;
                    st.mtime = self.mtime;
                    st.size = size;
                    st.comp_size = size;
                    st.comp_method = sys::ZIP_CM_STORE;
                    st.encryption_method = sys::ZIP_EM_NONE;
                    st.valid = sys::ZIP_STAT_MTIME
                        | sys::ZIP_STAT_SIZE
                        | sys::ZIP_STAT_COMP_SIZE
                        | sys::ZIP_STAT_COMP_METHOD
                        | sys::ZIP_STAT_ENCRYPTION_METHOD;
                }
                size_of::<zip_stat_t>() as i64
            }
            sys::ZIP_SOURCE_ERROR => unsafe { sys::zip_error_to_data(&self.error, data, len) },

            // Seekable read ops
            sys::ZIP_SOURCE_SEEK => {
                let (at, size) = (self.in_offset as u64, self.in_str.len() as u64);
                let new = unsafe {
                    sys::zip_source_seek_compute_offset(at, size, data, len, &mut self.error)
                };
                if new < 0 {
                    return -1;
                }
                self.in_offset = new as usize;
                0
            }
            sys::ZIP_SOURCE_TELL => self.tell(self.in_offset),

            // Write ops
            sys::ZIP_SOURCE_BEGIN_WRITE | sys::ZIP_SOURCE_ROLLBACK_WRITE => {
                self.out_str = Vec::new();
                0
            }
            sys::ZIP_SOURCE_WRITE => {
                let n = len as usize;
                let Some(end) = self.out_offset.checked_add(n) else {
                    return self.fail(sys::ZIP_ER_MEMORY, 0);
                };
                if n > 0 {
                    if end > self.out_str.len() {
                        self.out_str.resize(end, 0);
                    }
                    let from = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), n) };
                    self.out_str[self.out_offset..end].copy_from_slice(from);
                    self.out_offset = end;
                }
                len as i64
            }
            sys::ZIP_SOURCE_COMMIT_WRITE => {
                self.in_str = PhpStr::from(&std::mem::take(&mut self.out_str)[..]);
                if let Some(dest) = &self.dest {
                    *dest.borrow_mut() = Some(self.in_str.clone());
                }
                0
            }
            sys::ZIP_SOURCE_SEEK_WRITE => {
                let (at, size) = (self.out_offset as u64, self.out_str.len() as u64);
                let new = unsafe {
                    sys::zip_source_seek_compute_offset(at, size, data, len, &mut self.error)
                };
                if new < 0 {
                    return -1;
                }
                self.out_offset = new as usize;
                0
            }
            sys::ZIP_SOURCE_TELL_WRITE => self.tell(self.out_offset),
            sys::ZIP_SOURCE_REMOVE => {
                self.in_str = PhpStr::default();
                self.in_offset = 0;
                0
            }
            _ => self.fail(sys::ZIP_ER_OPNOTSUPP, 0),
        }
    }

    fn tell(&mut self, offset: usize) -> i64 {
        if offset > INT64_MAX {
            return self.fail(sys::ZIP_ER_TELL, libc::EOVERFLOW);
        }
        offset as i64
    }
}

/// php_zip_create_string_source: a source that reads `str`. What libzip
/// writes to it replaces the string, and goes to `dest`.
pub(super) fn create_string_source(
    str: PhpStr,
    dest: Option<Dest>,
    err: *mut zip_error_t,
) -> *mut zip_source_t {
    if let Some(d) = &dest {
        *d.borrow_mut() = Some(str.clone());
    }
    let mut ctx = Box::new(StringSource {
        in_str: str,
        in_offset: 0,
        mtime: unsafe { libc::time(ptr::null_mut()) },
        out_str: Vec::new(),
        out_offset: 0,
        dest,
        error: zip_error_t {
            zip_err: 0,
            sys_err: 0,
            str_: ptr::null_mut(),
        },
    });
    unsafe { sys::zip_error_init(&mut ctx.error) };
    let ctx = Box::into_raw(ctx);
    let zs = unsafe { sys::zip_source_function_create(string_cb, ctx.cast(), err) };
    if zs.is_null() {
        // SAFETY: libzip did not take the pointer.
        drop(unsafe { Box::from_raw(ctx) });
    }
    zs
}
