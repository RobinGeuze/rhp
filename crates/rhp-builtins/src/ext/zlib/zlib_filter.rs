//! ext/zlib/zlib_filter.c: the zlib.inflate and zlib.deflate stream filters,
//! on C zlib with php's parameters.

use std::os::raw::{c_int, c_uint};

use libz_sys as z;
use rhp_values::ops::deref;
use rhp_values::{ArrayKey, Value};

use crate::main::streams::filter::{
    filter_warning, raise, write_seek_mode, Brigade, Filter, FilterOps, Seekable, Status,
    PSFS_FLAG_FLUSH_CLOSE, PSFS_FLAG_FLUSH_INC,
};
use crate::zend::zpp;
use crate::Host;

const BUF_LEN: usize = 0x8000;

/// php_zlib_filter_data. The z_stream is boxed: zlib keeps a pointer back
/// to it.
struct ZFilter {
    strm: Box<z::z_stream>,
    outbuf: Vec<u8>,
    finished: bool,
    inflate: bool,
    /// inflate's, to start over with.
    window: c_int,
}

/// inflateInit2.
///
/// # Safety
/// `strm` must hold no zlib state.
unsafe fn inflate_init2(strm: &mut z::z_stream, window: c_int) -> c_int {
    let size = std::mem::size_of::<z::z_stream>() as c_int;
    z::inflateInit2_(strm, window, z::zlibVersion(), size)
}

impl ZFilter {
    /// Move what zlib wrote to a new bucket on `outb`; true if there was any.
    fn drain(&mut self, outb: &Brigade) -> bool {
        let n = BUF_LEN - self.strm.avail_out as usize;
        if n == 0 {
            return false;
        }
        outb.append_data(self.outbuf[..n].to_vec());
        self.strm.avail_out = BUF_LEN as c_uint;
        self.strm.next_out = self.outbuf.as_mut_ptr();
        true
    }
}

impl FilterOps for ZFilter {
    fn label(&self) -> &'static str {
        if self.inflate {
            "zlib.inflate"
        } else {
            "zlib.deflate"
        }
    }

    /// php_zlib_inflate_seek and php_zlib_deflate_seek.
    fn seek(&mut self, host: &mut dyn Host, _: &Value, _: i64, _: i32, _: i64) -> bool {
        // SAFETY: the stream is initialised, but for an inflate stream that
        // ended (`finished`), whose state inflateEnd freed.
        let (status, what) = unsafe {
            match (self.inflate, self.finished) {
                (true, true) => (
                    inflate_init2(&mut self.strm, self.window),
                    "zlib.inflate: failed to reinitialize inflation state",
                ),
                (true, false) => (
                    z::inflateReset(&mut *self.strm),
                    "zlib.inflate: failed to reset inflation state",
                ),
                (false, _) => (
                    z::deflateReset(&mut *self.strm),
                    "zlib.deflate: failed to reset deflation state",
                ),
            }
        };
        if status != z::Z_OK {
            filter_warning(host, crate::E_WARNING, what);
            return false;
        }
        self.strm.next_in = std::ptr::null_mut();
        self.strm.avail_in = 0;
        self.strm.next_out = self.outbuf.as_mut_ptr();
        self.strm.avail_out = BUF_LEN as c_uint;
        self.finished = !self.inflate;
        true
    }

    fn filter(
        &mut self,
        host: &mut dyn Host,
        _stream: &Value,
        inb: &Brigade,
        outb: &Brigade,
        consumed: Option<&mut usize>,
        flags: i32,
    ) -> Status {
        let mut exit = Status::FeedMe;
        let mut n = 0;
        // SAFETY: the stream was initialised by inflateInit2_/deflateInit2_
        // and stays boxed; next_in points into `buf` only for the duration
        // of each call and next_out into our own `outbuf`.
        unsafe {
            while let Some(b) = inb.pop() {
                let buf = std::mem::take(&mut b.borrow_mut().buf);
                let mut bin = 0usize;
                while bin < buf.len() && !(self.inflate && self.finished) {
                    let desired = (buf.len() - bin).min(BUF_LEN);
                    self.strm.next_in = buf.as_ptr().add(bin) as *mut u8;
                    self.strm.avail_in = desired as c_uint;
                    let status = if self.inflate {
                        let mode = if flags & PSFS_FLAG_FLUSH_CLOSE != 0 {
                            z::Z_FINISH
                        } else {
                            z::Z_SYNC_FLUSH
                        };
                        let status = z::inflate(&mut *self.strm, mode);
                        if status == z::Z_STREAM_END {
                            z::inflateEnd(&mut *self.strm);
                            self.finished = true;
                            exit = Status::PassOn;
                        } else if status != z::Z_OK && status != z::Z_BUF_ERROR {
                            let msg = format!("zlib: {}", super::z_error(status));
                            self.strm.next_in = std::ptr::null_mut();
                            self.strm.avail_in = 0;
                            // Last: an error handler may remove this filter.
                            filter_warning(host, crate::E_NOTICE, &msg);
                            return Status::ErrFatal;
                        }
                        status
                    } else {
                        let mode = if flags & PSFS_FLAG_FLUSH_CLOSE != 0 {
                            z::Z_FULL_FLUSH
                        } else if flags & PSFS_FLAG_FLUSH_INC != 0 {
                            z::Z_SYNC_FLUSH
                        } else {
                            z::Z_NO_FLUSH
                        };
                        self.finished = mode != z::Z_NO_FLUSH;
                        let status = z::deflate(&mut *self.strm, mode);
                        if status != z::Z_OK {
                            return Status::ErrFatal;
                        }
                        status
                    };
                    let _ = status;
                    let used = desired - self.strm.avail_in as usize;
                    self.strm.next_in = std::ptr::null_mut();
                    self.strm.avail_in = 0;
                    bin += used;
                    if self.drain(outb) {
                        exit = Status::PassOn;
                    }
                }
                n += buf.len();
            }
            if self.inflate {
                if !self.finished && flags & PSFS_FLAG_FLUSH_CLOSE != 0 {
                    let mut status = z::Z_OK;
                    while status == z::Z_OK {
                        status = z::inflate(&mut *self.strm, z::Z_FINISH);
                        if self.drain(outb) {
                            exit = Status::PassOn;
                        }
                    }
                }
            } else if flags & PSFS_FLAG_FLUSH_CLOSE != 0
                || (flags & PSFS_FLAG_FLUSH_INC != 0 && !self.finished)
            {
                let mode = if flags & PSFS_FLAG_FLUSH_CLOSE != 0 {
                    z::Z_FINISH
                } else {
                    z::Z_SYNC_FLUSH
                };
                let mut status = z::Z_OK;
                while status == z::Z_OK {
                    status = z::deflate(&mut *self.strm, mode);
                    self.finished = true;
                    if self.drain(outb) {
                        exit = Status::PassOn;
                    }
                }
            }
        }
        if let Some(c) = consumed {
            *c = n;
        }
        exit
    }
}

impl Drop for ZFilter {
    fn drop(&mut self) {
        // SAFETY: the stream was initialised; End is skipped after an
        // inflate stream already ended.
        unsafe {
            if self.inflate {
                if !self.finished {
                    z::inflateEnd(&mut *self.strm);
                }
            } else {
                z::deflateEnd(&mut *self.strm);
            }
        }
    }
}

fn param(params: &Value, key: &str) -> Option<Value> {
    match params {
        Value::Array(a) => a.get(&ArrayKey::from_bytes(key.as_bytes())).map(deref),
        Value::Object(o) => o
            .borrow()
            .props()
            .get(&rhp_values::PhpStr::from_bytes(key.as_bytes()))
            .map(deref),
        _ => None,
    }
}

/// `zval_get_long`, an exception staying pending.
fn get_long(host: &mut dyn Host, v: &Value) -> i64 {
    zpp::zval_get_long(host, v).unwrap_or_else(|t| {
        host.set_pending_throw(t);
        0
    })
}

/// php_zlib_filter_create.
pub(crate) fn create(host: &mut dyn Host, name: &[u8], params: Option<&Value>) -> Option<Filter> {
    let params = params.map(deref);
    if let Some(Value::Object(_) | Value::Closure(_)) = &params {
        let mut msg = format!(
            "{}(): Passing an object for filter parameters for ",
            host.active_function_name()
        )
        .into_bytes();
        msg.extend(name.iter().take_while(|&&b| b != 0));
        msg.extend_from_slice(b" is deprecated, call get_object_vars() first instead");
        raise(host, crate::E_DEPRECATED, &msg);
        if host.has_pending_throw() {
            return None;
        }
    }
    let write_seekable = write_seek_mode(host, params.as_ref())?;
    let warn = |host: &mut dyn Host, msg: String| filter_warning(host, crate::E_WARNING, &msg);
    let mut f = ZFilter {
        strm: Box::new(super::zraw::new_stream()),
        outbuf: vec![0u8; BUF_LEN],
        finished: false,
        inflate: true,
        window: 0,
    };
    f.strm.avail_out = BUF_LEN as c_uint;
    f.strm.next_out = f.outbuf.as_mut_ptr();
    f.strm.data_type = z::Z_ASCII;
    let status;
    if name.eq_ignore_ascii_case(b"zlib.inflate") {
        let mut window: i64 = -15;
        if let Some(t) = params.as_ref().and_then(|p| param(p, "window")) {
            let t = get_long(host, &t);
            if !(-15..=15 + 32).contains(&t) {
                warn(
                    host,
                    format!("Invalid parameter given for window size ({t})"),
                );
            } else {
                window = t;
            }
        }
        // SAFETY: a fresh boxed stream.
        status = unsafe { inflate_init2(&mut f.strm, window as c_int) };
        f.window = window as c_int;
    } else if name.eq_ignore_ascii_case(b"zlib.deflate") {
        let mut level: i64 = -1;
        let mut window: i64 = -15;
        let mut mem: i64 = 9;
        let mut set_level = |host: &mut dyn Host, t: i64| {
            if !(-1..=9).contains(&t) {
                warn(host, format!("Invalid compression level specified. ({t})"));
            } else {
                level = t;
            }
        };
        match &params {
            None => {}
            Some(p @ (Value::Array(_) | Value::Object(_) | Value::Closure(_))) => {
                if let Some(t) = param(p, "memory") {
                    let t = get_long(host, &t);
                    if !(1..=9).contains(&t) {
                        warn(
                            host,
                            format!("Invalid parameter given for memory level ({t})"),
                        );
                    } else {
                        mem = t;
                    }
                }
                if let Some(t) = param(p, "window") {
                    let t = get_long(host, &t);
                    if !(-15..=15 + 16).contains(&t) {
                        warn(
                            host,
                            format!("Invalid parameter given for window size ({t})"),
                        );
                    } else {
                        window = t;
                    }
                }
                if let Some(t) = param(p, "level") {
                    let t = get_long(host, &t);
                    set_level(host, t);
                }
            }
            Some(v @ (Value::Str(_) | Value::Float(_) | Value::Int(_))) => {
                let t = get_long(host, v);
                set_level(host, t);
            }
            Some(_) => warn(host, "Invalid filter parameter, ignored".to_string()),
        }
        f.inflate = false;
        // SAFETY: a fresh boxed stream.
        status = unsafe {
            z::deflateInit2_(
                &mut *f.strm,
                level as c_int,
                z::Z_DEFLATED,
                window as c_int,
                mem as c_int,
                0,
                z::zlibVersion(),
                std::mem::size_of::<z::z_stream>() as c_int,
            )
        };
        f.finished = true;
    } else {
        // zlib's End calls check for a never-initialised stream.
        return None;
    }
    if status != z::Z_OK {
        return None;
    }
    Some(Filter::new(f, Seekable::Start, write_seekable))
}
