//! ext/iconv/iconv.c's convert.iconv.* stream filter.

use std::ffi::CString;

use rhp_values::Value;

use super::sys::{errno, Cd, Locale, FAILED};
use super::CSNMAXLEN;
use crate::main::streams::filter::{
    filter_warning, write_seek_mode, Brigade, Filter, FilterOps, Seekable, Status, PSFS_FLAG_NORMAL,
};
use crate::Host;

/// `sizeof(self->stub)`.
const STUB_LEN: usize = 128;

struct IconvFilter {
    cd: Cd,
    from: String,
    to: String,
    /// The start of a character that is still incomplete. It stays when a
    /// call fails.
    stub: Vec<u8>,
}

enum Fail {
    Warn(&'static str),
}

impl IconvFilter {
    /// php_iconv_stream_filter_append_bucket.
    fn append_bucket(
        &mut self,
        outb: &Brigade,
        input: Option<&[u8]>,
        consumed: &mut usize,
    ) -> Result<(), Fail> {
        let _loc = Locale::enter();
        let initial = input.map_or(64, |b| b.len());
        let mut out = vec![0u8; initial];
        let mut pos = 0usize;
        let mut rest: &[u8] = input.unwrap_or(&[]);
        let mut icnt_null = 1usize;
        let grow = |out: &mut Vec<u8>| {
            let n = out.len() << 1;
            out.resize(n, 0);
        };
        if !self.stub.is_empty() {
            // `pt`; `tcnt` is what follows it in the stub
            let mut at = 0usize;
            while at < self.stub.len() {
                let mut tin = &self.stub[at..];
                let r = self.cd.conv(&mut tin, &mut out, &mut pos);
                at = self.stub.len() - tin.len();
                if r == FAILED {
                    match errno() {
                        libc::EILSEQ => return Err(Fail::Warn("invalid multibyte sequence")),
                        libc::EINVAL if input.is_none() => {
                            return Err(Fail::Warn("invalid multibyte sequence"))
                        }
                        libc::EINVAL => match rest.split_first() {
                            Some(_) if self.stub.len() >= STUB_LEN => {
                                return Err(Fail::Warn("insufficient buffer"));
                            }
                            Some((&c, tail)) => {
                                self.stub.push(c);
                                rest = tail;
                                at = 0;
                            }
                            // php sets tcnt to 0 to leave the loop, which
                            // also forgets the incomplete character: one that
                            // comes in three pieces is lost.
                            None => at = self.stub.len(),
                        },
                        libc::E2BIG => grow(&mut out),
                        _ => return Err(Fail::Warn("unknown error")),
                    }
                }
            }
            self.stub.clear();
        }
        loop {
            let icnt = if input.is_some() {
                rest.len()
            } else {
                icnt_null
            };
            if icnt == 0 {
                break;
            }
            let r = if input.is_none() {
                self.cd.flush(&mut out, &mut pos)
            } else {
                self.cd.conv(&mut rest, &mut out, &mut pos)
            };
            if r == FAILED {
                match errno() {
                    libc::EILSEQ => return Err(Fail::Warn("invalid multibyte sequence")),
                    libc::EINVAL => {
                        if input.is_some() {
                            if rest.len() > STUB_LEN {
                                return Err(Fail::Warn("insufficient buffer"));
                            }
                            self.stub = rest.to_vec();
                            rest = &[];
                        } else {
                            return Err(Fail::Warn("unexpected octet values"));
                        }
                    }
                    libc::E2BIG => grow(&mut out),
                    _ => return Err(Fail::Warn("unknown error")),
                }
            } else if input.is_none() {
                icnt_null = 0;
            }
        }
        if pos > 0 {
            out.truncate(pos);
            outb.append_data(out);
        }
        *consumed += input.map_or(0, |b| b.len()) - rest.len();
        Ok(())
    }

    fn warn(&self, host: &mut dyn Host, f: Fail) {
        let Fail::Warn(what) = f;
        let msg = format!(
            "iconv stream filter (\"{}\"=>\"{}\"): {what}",
            self.from, self.to
        );
        filter_warning(host, crate::E_WARNING, &msg);
    }
}

impl FilterOps for IconvFilter {
    fn label(&self) -> &'static str {
        "convert.iconv.*"
    }

    /// php_iconv_stream_filter_seek.
    fn seek(&mut self, host: &mut dyn Host, _: &Value, _: i64, _: i32, _: i64) -> bool {
        self.stub.clear();
        let cd = match (
            CString::new(self.to.as_bytes()),
            CString::new(self.from.as_bytes()),
        ) {
            (Ok(to), Ok(from)) => {
                let _loc = Locale::enter();
                Cd::open(&to, &from)
            }
            _ => None,
        };
        match cd {
            Some(cd) => {
                self.cd = cd;
                true
            }
            None => {
                self.warn(host, Fail::Warn("failed to reset conversion state"));
                false
            }
        }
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
        let mut n = 0;
        while let Some(b) = inb.pop() {
            let data = std::mem::take(&mut b.borrow_mut().buf);
            if let Err(f) = self.append_bucket(outb, Some(&data), &mut n) {
                self.warn(host, f);
                return Status::ErrFatal;
            }
        }
        if flags != PSFS_FLAG_NORMAL {
            if let Err(f) = self.append_bucket(outb, None, &mut n) {
                self.warn(host, f);
                return Status::ErrFatal;
            }
        }
        if let Some(c) = consumed {
            *c = n;
        }
        Status::PassOn
    }
}

/// php_iconv_stream_filter_factory_create: "convert.iconv.FROM/TO" (or
/// "FROM.TO").
pub(crate) fn create(host: &mut dyn Host, name: &[u8], params: Option<&Value>) -> Option<Filter> {
    let write_seekable = write_seek_mode(host, params)?;
    let first = name.iter().position(|&c| c == b'.')? + 1;
    let from_start = name[first..].iter().position(|&c| c == b'.')? + first + 1;
    let rest = &name[from_start..];
    let sep = rest.iter().position(|&c| c == b'/' || c == b'.')?;
    let (from, to) = (&rest[..sep], &rest[sep + 1..]);
    if from.len() >= CSNMAXLEN || to.len() >= CSNMAXLEN {
        return None;
    }
    let cfrom = CString::new(from).ok()?;
    let cto = CString::new(to).ok()?;
    let _loc = Locale::enter();
    let cd = Cd::open(&cto, &cfrom)?;
    let ops = IconvFilter {
        cd,
        from: String::from_utf8_lossy(from).into_owned(),
        to: String::from_utf8_lossy(to).into_owned(),
        stub: Vec::new(),
    };
    Some(Filter::new(ops, Seekable::Start, write_seekable))
}
