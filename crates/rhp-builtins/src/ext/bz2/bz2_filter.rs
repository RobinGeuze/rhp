//! ext/bz2/bz2_filter.c: the bzip2.compress and bzip2.decompress stream
//! filters (libbz2 through the bzip2 crate, 2048-byte windows as php).

use bzip2::{Action, Compress, Compression, Decompress, Status as BzStatus};
use rhp_values::ops::deref;
use rhp_values::{conv, Value};

use crate::main::streams::filter::{
    self, filter_warning, write_seek_mode, Brigade, Filter, FilterOps, Seekable, Status,
    PSFS_FLAG_FLUSH_CLOSE, PSFS_FLAG_FLUSH_INC,
};
use crate::zend::zpp;
use crate::Host;

const BUF_LEN: usize = 2048;

enum DState {
    Uninit,
    Running(Decompress),
    Finished,
}

struct BzDecompress {
    state: DState,
    /// `outbuf` up to `strm.next_out`: what a failed call decompressed, which
    /// goes out with the next one's.
    pending: Vec<u8>,
    small: bool,
    concatenated: bool,
}

struct BzCompress {
    strm: Compress,
    /// As in [`BzDecompress`]. Input that ends the stream at once is such an
    /// error to php.
    pending: Vec<u8>,
    flushed: bool,
    /// The options, to start over with.
    blocks: u32,
    work: u32,
}

/// `BZ2_bzDecompress` into what is left of the output buffer after `pending`.
fn decompress(
    d: &mut Decompress,
    input: &[u8],
    pending: &mut Vec<u8>,
) -> Result<BzStatus, bzip2::Error> {
    let mut out = [0u8; BUF_LEN];
    let before = d.total_out();
    let status = d.decompress(input, &mut out[pending.len()..]);
    let produced = (d.total_out() - before) as usize;
    pending.extend_from_slice(&out[..produced]);
    status
}

impl FilterOps for BzDecompress {
    fn label(&self) -> &'static str {
        "bzip2.decompress"
    }

    /// php_bz2_decompress_seek: the next data starts a new stream.
    fn seek(&mut self, _: &mut dyn Host, _: &Value, _: i64, _: i32, _: i64) -> bool {
        self.state = DState::Uninit;
        self.pending.clear();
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
        let mut n = 0usize;
        while let Some(b) = inb.pop() {
            let buf = std::mem::take(&mut b.borrow_mut().buf);
            let mut bin = 0;
            while bin < buf.len() {
                if matches!(self.state, DState::Uninit) {
                    self.state = DState::Running(Decompress::new(self.small));
                }
                let DState::Running(d) = &mut self.state else {
                    n += buf.len();
                    break;
                };
                let desired = (buf.len() - bin).min(BUF_LEN);
                let in0 = d.total_in();
                let status = decompress(d, &buf[bin..bin + desired], &mut self.pending);
                let used = (d.total_in() - in0) as usize;
                let end = match status {
                    Ok(BzStatus::StreamEnd) => {
                        self.state = if self.concatenated {
                            DState::Uninit
                        } else {
                            DState::Finished
                        };
                        true
                    }
                    Ok(BzStatus::Ok) => false,
                    _ => {
                        filter_warning(host, crate::E_NOTICE, "bzip2 decompression failed");
                        return Status::ErrFatal;
                    }
                };
                n += used;
                bin += used;
                if !self.pending.is_empty() {
                    outb.append_data(std::mem::take(&mut self.pending));
                    exit = Status::PassOn;
                } else if end {
                    return Status::PassOn;
                }
            }
        }
        if flags & PSFS_FLAG_FLUSH_CLOSE != 0 {
            if let DState::Running(d) = &mut self.state {
                loop {
                    let status = decompress(d, &[], &mut self.pending);
                    if !self.pending.is_empty() {
                        outb.append_data(std::mem::take(&mut self.pending));
                        exit = Status::PassOn;
                    } else if matches!(status, Ok(BzStatus::Ok)) {
                        break;
                    }
                    if !matches!(status, Ok(BzStatus::Ok)) {
                        break;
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

impl BzCompress {
    /// `BZ2_bzCompress` into what is left of the output buffer.
    fn compress(&mut self, input: &[u8], action: Action) -> Result<BzStatus, bzip2::Error> {
        let mut out = [0u8; BUF_LEN];
        let before = self.strm.total_out();
        let status = self
            .strm
            .compress(input, &mut out[self.pending.len()..], action);
        let produced = (self.strm.total_out() - before) as usize;
        self.pending.extend_from_slice(&out[..produced]);
        status
    }
}

impl FilterOps for BzCompress {
    fn label(&self) -> &'static str {
        "bzip2.compress"
    }

    /// php_bz2_compress_seek.
    fn seek(&mut self, _: &mut dyn Host, _: &Value, _: i64, _: i32, _: i64) -> bool {
        self.strm = Compress::new(Compression::new(self.blocks), self.work);
        self.pending.clear();
        self.flushed = true;
        true
    }

    fn filter(
        &mut self,
        _host: &mut dyn Host,
        _stream: &Value,
        inb: &Brigade,
        outb: &Brigade,
        consumed: Option<&mut usize>,
        flags: i32,
    ) -> Status {
        let mut exit = Status::FeedMe;
        let mut n = 0usize;
        let close = flags & PSFS_FLAG_FLUSH_CLOSE != 0;
        while let Some(b) = inb.pop() {
            let buf = std::mem::take(&mut b.borrow_mut().buf);
            let mut bin = 0;
            while bin < buf.len() {
                let desired = (buf.len() - bin).min(BUF_LEN);
                let action = if close {
                    Action::Finish
                } else if flags & PSFS_FLAG_FLUSH_INC != 0 {
                    Action::Flush
                } else {
                    Action::Run
                };
                self.flushed = action != Action::Run;
                let in0 = self.strm.total_in();
                match self.compress(&buf[bin..bin + desired], action) {
                    Ok(BzStatus::RunOk | BzStatus::FlushOk | BzStatus::FinishOk) => {}
                    _ => return Status::ErrFatal,
                }
                let used = (self.strm.total_in() - in0) as usize;
                n += used;
                bin += used;
                if !self.pending.is_empty() {
                    outb.append_data(std::mem::take(&mut self.pending));
                    exit = Status::PassOn;
                }
            }
        }
        if close || (flags & PSFS_FLAG_FLUSH_INC != 0 && !self.flushed) {
            let (action, again) = if close {
                (Action::Finish, BzStatus::FinishOk)
            } else {
                (Action::Flush, BzStatus::FlushOk)
            };
            loop {
                let status = self.compress(&[], action);
                self.flushed = true;
                if !self.pending.is_empty() {
                    outb.append_data(std::mem::take(&mut self.pending));
                    exit = Status::PassOn;
                }
                if status.ok() != Some(again) {
                    break;
                }
            }
        }
        if let Some(c) = consumed {
            *c = n;
        }
        exit
    }
}

/// php_error_docref("filters.compression", ...).
fn warn(host: &mut dyn Host, msg: String) {
    filter_warning(host, crate::E_WARNING, &msg);
}

/// An object as filter parameters: deprecated. False when the handler threw.
fn object_params(host: &mut dyn Host, params: &Value, filter: &str) -> bool {
    if !matches!(params, Value::Object(_) | Value::Closure(_)) {
        return true;
    }
    let msg = format!(
        "Passing an object for filter parameters for {filter} is deprecated, \
         call get_object_vars() first instead"
    );
    filter_warning(host, crate::E_DEPRECATED, &msg);
    !host.has_pending_throw()
}

/// An int of `params` within `range`; `Err` after a warning. `what` names
/// it in the type and in the range warning.
fn int_param(
    host: &mut dyn Host,
    params: &Value,
    key: &str,
    range: std::ops::RangeInclusive<i64>,
    what: (&str, &str),
) -> Result<Option<u32>, ()> {
    let Some(v) = filter::param(host, params, key) else {
        return Ok(None);
    };
    let n = zpp::try_get_long(host, &v).unwrap_or_else(|t| {
        host.set_pending_throw(t);
        None
    });
    match n {
        None => {
            let given = zpp::zval_type_name(host, &v);
            warn(
                host,
                format!("{} parameter must be of type int, {given} given", what.0),
            );
            Err(())
        }
        Some(n) if !range.contains(&n) => {
            let (lo, hi) = (range.start(), range.end());
            warn(
                host,
                format!("{} must be between {lo} and {hi}, {n} given", what.1),
            );
            Err(())
        }
        Some(n) => Ok(Some(n as u32)),
    }
}

/// `zend_is_true`, which warns about NAN.
fn is_true(host: &mut dyn Host, v: &Value) -> bool {
    if matches!(v, Value::Float(f) if f.is_nan()) {
        if let Err(t) = crate::zend::operators::nan_coerced(host, "bool") {
            host.set_pending_throw(t);
        }
    }
    conv::to_bool(v)
}

/// php_bz2_decompress_filter_create.
fn create_decompress(host: &mut dyn Host, params: Option<&Value>) -> Option<Filter> {
    let (mut small, mut concatenated) = (false, false);
    let mut write_seekable = Seekable::Always;
    match params {
        None => {}
        Some(Value::Bool(b)) => small = *b,
        Some(p @ (Value::Array(_) | Value::Object(_) | Value::Closure(_))) => {
            if !object_params(host, p, "bzip2.decompress") {
                return None;
            }
            write_seekable = write_seek_mode(host, params)?;
            if let Some(v) = filter::param(host, p, "concatenated") {
                concatenated = is_true(host, &v);
            }
            if let Some(v) = filter::param(host, p, "small") {
                small = is_true(host, &v);
            }
        }
        Some(v) => {
            let given = zpp::zval_type_name(host, v);
            warn(
                host,
                format!(
                    "Filter parameters for bzip2.decompress filter must be of type \
                     array|object|bool, {given} given"
                ),
            );
            return None;
        }
    }
    let ops = BzDecompress {
        state: DState::Uninit,
        pending: Vec::new(),
        small,
        concatenated,
    };
    Some(Filter::new(ops, Seekable::Start, write_seekable))
}

/// php_bz2_compress_filter_create.
fn create_compress(host: &mut dyn Host, params: Option<&Value>) -> Option<Filter> {
    // PHP_BZ2_FILTER_DEFAULT_BLOCKSIZE / _WORKFACTOR
    let (mut blocks, mut work) = (4u32, 0u32);
    let mut write_seekable = Seekable::Always;
    match params {
        None => {}
        Some(p @ (Value::Array(_) | Value::Object(_) | Value::Closure(_))) => {
            if !object_params(host, p, "bzip2.compress") {
                return None;
            }
            write_seekable = write_seek_mode(host, params)?;
            let what = ("Number of blocks", "Number of blocks to allocate");
            if let Some(n) = int_param(host, p, "blocks", 1..=9, what).ok()? {
                blocks = n;
            }
            let what = ("Work factor", "Work factor");
            if let Some(n) = int_param(host, p, "work", 0..=250, what).ok()? {
                work = n;
            }
        }
        Some(v) => {
            let given = zpp::zval_type_name(host, v);
            warn(
                host,
                format!(
                    "Filter parameters for bzip2.compress filter must be of type \
                     array|object, {given} given"
                ),
            );
            return None;
        }
    }
    let ops = BzCompress {
        strm: Compress::new(Compression::new(blocks), work),
        pending: Vec::new(),
        flushed: true,
        blocks,
        work,
    };
    Some(Filter::new(ops, Seekable::Start, write_seekable))
}

/// php_bz2_filter_create.
pub(crate) fn create(host: &mut dyn Host, name: &[u8], params: Option<&Value>) -> Option<Filter> {
    let params = params.map(deref);
    if name.eq_ignore_ascii_case(b"bzip2.decompress") {
        create_decompress(host, params.as_ref())
    } else if name.eq_ignore_ascii_case(b"bzip2.compress") {
        create_compress(host, params.as_ref())
    } else {
        None
    }
}
