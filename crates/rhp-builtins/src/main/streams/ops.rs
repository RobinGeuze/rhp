//! A stream whose I/O an extension implements, as php's `php_stream_ops`,
//! under a port of php's generic stream layer (main/streams/streams.c): the
//! read buffer, the logical position, the eof flag, buffered seeks and
//! forward-seek emulation. The VM keeps one per such stream resource (zip
//! entries, gz and bz2 files, SQLite blobs) and forwards
//! fread/fwrite/fgets/fseek/fflush/fstat/fclose to it.

use rhp_values::{mem, Value};

use crate::{Host, StatInfo, Thrown};

/// php's default chunk size.
const CHUNK: usize = 8192;

/// `php_stream_ops`.
pub trait StreamOps {
    /// `ops->label`: the meta data's `stream_type`.
    fn label(&self) -> &'static str;
    /// `ops->read`: fill `buf`, return the byte count or -1. Sets `*eof` as
    /// php's ops set `stream->eof`; php_error_docref()'s go to `diags`
    /// (level, message without the function prefix), stream errors to
    /// [`super::stream_errors::push`].
    fn read(&mut self, buf: &mut [u8], eof: &mut bool, diags: &mut Vec<(i64, String)>) -> isize;
    /// `ops->write`: the bytes taken, or -1.
    fn write(&mut self, data: &[u8]) -> isize;
    /// `ops->flush`: 0 when it succeeded.
    fn flush(&mut self) -> i32 {
        0
    }
    /// Whether the ops have a `seek`.
    fn can_seek(&self) -> bool {
        false
    }
    /// `ops->seek` to an absolute offset (`SEEK_SET`) or relative to the
    /// end: 0 or -1. The new offset goes to `newoffs`, the stream's
    /// position, which a failure may set as well.
    fn seek(&mut self, _offset: i64, _whence: i32, _newoffs: &mut i64) -> i32 {
        -1
    }
    /// `ops->stat`.
    fn stat(&mut self) -> Option<StatInfo> {
        None
    }
    /// `ops->close(stream, 1)`. It may reach PHP (a zip archive closing
    /// runs its callbacks); an exception from there is returned. Else whether
    /// it returned 0, which is what `fclose` answers.
    fn close(&mut self, host: &mut dyn Host) -> Result<bool, Thrown>;
    /// Whether the close may reach PHP: such a stream closes at once when its
    /// last reference goes, and with a host at the end of the request.
    fn close_runs_code(&self) -> bool {
        false
    }
    /// The stream under this one that `ops->set_option` hands the locking
    /// and meta data options to (`php_gziop_set_option`).
    fn inner(&self) -> Option<&Value> {
        None
    }
    /// The library's last error, of a stream with functions that ask for it
    /// (`bzerrno`).
    fn error(&self) -> Option<i64> {
        None
    }
    /// The descriptor `ops->cast` gives stream_select() and to who asks for
    /// one.
    fn fd(&self) -> Option<i32> {
        None
    }
    /// Whether `PHP_STREAM_OPTION_CHECK_LIVENESS` does not fail; the stream
    /// is at its end when it does.
    fn alive(&self) -> bool {
        true
    }
    /// `PHP_STREAM_OPTION_BLOCKING`; none when the ops do not have it.
    fn set_blocking(&mut self, _blocking: bool) -> Option<bool> {
        None
    }
}

/// A `php_stream` over [`StreamOps`].
pub struct OpsStream {
    ops: Box<dyn StreamOps>,
    readbuf: Vec<u8>,
    readpos: usize,
    writepos: usize,
    /// `stream->position`.
    position: i64,
    /// `stream->eof`.
    eof: bool,
    /// `PHP_STREAM_FLAG_NO_BUFFER`: reads go past the read buffer.
    pub no_buffer: bool,
    /// `PHP_STREAM_FLAG_WAS_WRITTEN`: closing flushes first.
    was_written: bool,
    /// The mode it was opened with.
    pub mode: Vec<u8>,
    /// `stream->orig_path` (the meta data's `uri`).
    pub uri: Vec<u8>,
    /// `wrapper->wops->label` for a stream a wrapper opened; none for one a
    /// builtin made (`ZipArchive::getStream`).
    pub wrapper_label: Option<&'static str>,
    /// The php_error_docref() diagnostics of the last operation, for the VM
    /// to report under the running builtin.
    pub diags: Vec<(i64, String)>,
}

impl OpsStream {
    pub fn new(ops: Box<dyn StreamOps>, mode: &[u8], uri: Vec<u8>) -> OpsStream {
        OpsStream {
            ops,
            readbuf: Vec::new(),
            readpos: 0,
            writepos: 0,
            position: 0,
            eof: false,
            no_buffer: false,
            was_written: false,
            mode: mode.to_vec(),
            uri,
            wrapper_label: None,
            diags: Vec::new(),
        }
    }

    /// The end of `php_stream_open_wrapper_ex`: a stream opened for append
    /// asks where it starts.
    pub fn opened_for_append(&mut self) {
        if self.ops.can_seek() && self.mode.contains(&b'a') && self.position == 0 {
            let mut at = 0;
            if self.ops.seek(0, libc::SEEK_CUR, &mut at) == 0 {
                self.position = at;
            }
        }
    }

    pub fn label(&self) -> &'static str {
        self.ops.label()
    }

    pub fn seekable(&self) -> bool {
        self.ops.can_seek()
    }

    /// `stream->eof` (the meta data's `eof`).
    pub fn eof_flag(&self) -> bool {
        self.eof
    }

    /// `stream->writepos - stream->readpos` (the meta data's `unread_bytes`).
    pub fn unread(&self) -> usize {
        self.writepos - self.readpos
    }

    /// `_php_stream_fill_read_buffer` without filters.
    fn fill(&mut self, size: usize) -> bool {
        if self.writepos - self.readpos < size {
            if self.readbuf.len() - self.writepos < CHUNK {
                if self.writepos > self.readpos {
                    self.readbuf.copy_within(self.readpos..self.writepos, 0);
                }
                self.writepos -= self.readpos;
                self.readpos = 0;
            }
            if self.readbuf.len() - self.writepos < CHUNK {
                let n = self.readbuf.len() + CHUNK;
                self.readbuf.resize(n, 0);
            }
            let wp = self.writepos;
            let got = self
                .ops
                .read(&mut self.readbuf[wp..], &mut self.eof, &mut self.diags);
            if got < 0 {
                return false;
            }
            self.writepos += got as usize;
        }
        true
    }

    /// `php_stream_read`: at most `size` bytes, one read (the stream is not
    /// a plain file or memory stream). `None` is a failed read with nothing
    /// read before it.
    pub fn read(&mut self, size: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(size.min(CHUNK));
        let n = (self.writepos - self.readpos).min(size);
        out.extend_from_slice(&self.readbuf[self.readpos..self.readpos + n]);
        self.readpos += n;
        let size = size - n;
        if size > 0 && self.no_buffer {
            out.resize(n + size, 0);
            let got = self.ops.read(&mut out[n..], &mut self.eof, &mut self.diags);
            out.truncate(n + got.max(0) as usize);
            if got < 0 && n == 0 {
                return None;
            }
        } else if size > 0 {
            if self.fill(size) {
                let n = (self.writepos - self.readpos).min(size);
                out.extend_from_slice(&self.readbuf[self.readpos..self.readpos + n]);
                self.readpos += n;
            } else if out.is_empty() {
                return None;
            }
        }
        self.position += out.len() as i64;
        Some(out)
    }

    /// `_php_stream_copy_to_mem` with `PHP_STREAM_COPY_ALL`: read until a
    /// read returns nothing.
    pub fn read_all(&mut self) -> Vec<u8> {
        let size = self.ops.stat().map_or(0, |s| s.size as i64);
        let mut buflen = CHUNK;
        if size > 0 {
            buflen += (size - self.position).max(0) as usize;
        }
        let mut out = Vec::new();
        loop {
            match self.read(buflen - out.len()) {
                Some(b) if !b.is_empty() && mem::grow_buffer(&mut out, b.len()) => {
                    out.extend_from_slice(&b)
                }
                _ => break,
            }
            if out.len() + CHUNK / 4 >= buflen {
                buflen += CHUNK;
            }
        }
        out
    }

    /// `_php_stream_get_line`: up to and including a newline, at most
    /// `max` bytes (`fgets`'s length minus one), else grow until a newline
    /// or the end. `None` when nothing was read.
    pub fn gets(&mut self, max: Option<usize>) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut left = max;
        if left == Some(0) {
            return None;
        }
        loop {
            let avail = self.writepos - self.readpos;
            if avail > 0 {
                let chunk = &self.readbuf[self.readpos..self.writepos];
                let (mut n, mut done) = match chunk.iter().position(|&b| b == b'\n') {
                    Some(i) => (i + 1, true),
                    None => (avail, false),
                };
                if let Some(l) = left {
                    if n >= l {
                        n = l;
                        done = true;
                    }
                }
                out.extend_from_slice(&chunk[..n]);
                self.position += n as i64;
                self.readpos += n;
                if let Some(l) = left.as_mut() {
                    *l -= n;
                }
                if done {
                    break;
                }
            } else if self.eof || mem::has_oom() {
                break;
            } else {
                let toread = left.map_or(CHUNK, |l| l.min(CHUNK));
                self.fill(toread);
                if self.writepos == self.readpos {
                    break;
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// `_php_stream_eof`: buffered data is never eof.
    pub fn eof(&self) -> bool {
        self.writepos == self.readpos && (self.eof || !self.ops.alive())
    }

    /// `php_stream_write_buffer`: `None` when nothing could be written.
    pub fn write(&mut self, data: &[u8]) -> Option<usize> {
        // A seekable stream's buffer is dropped (and the position kept) before
        // writing, as php does.
        if self.ops.can_seek() && self.readpos != self.writepos {
            self.readpos = 0;
            self.writepos = 0;
            let at = self.position;
            self.ops.seek(at, libc::SEEK_SET, &mut self.position);
        }
        let mut done = 0;
        while done < data.len() {
            let n = self.ops.write(&data[done..]);
            if n <= 0 {
                if done == 0 && n < 0 {
                    self.was_written = true;
                    return None;
                }
                break;
            }
            done += n as usize;
            self.position += n as i64;
        }
        self.was_written |= done > 0;
        Some(done)
    }

    /// The VM wrote `n` bytes for the ops (`php://output`).
    pub fn wrote(&mut self, n: usize) {
        self.position += n as i64;
    }

    /// `php_stream_flush` after the write filters: whether it succeeded.
    pub fn flush(&mut self) -> bool {
        self.was_written = false;
        self.ops.flush() == 0
    }

    /// `_php_stream_seek`: 0 or -1. The "does not support seeking" warning
    /// is the caller's.
    pub fn seek(&mut self, offset: i64, whence: i32) -> i32 {
        let avail = if self.no_buffer {
            0
        } else {
            (self.writepos - self.readpos) as i64
        };
        match whence {
            libc::SEEK_CUR if offset > 0 && offset <= avail => {
                self.readpos += offset as usize;
                self.position += offset;
                self.eof = false;
                return 0;
            }
            libc::SEEK_SET if offset > self.position && offset <= self.position + avail => {
                self.readpos += (offset - self.position) as usize;
                self.position = offset;
                self.eof = false;
                return 0;
            }
            _ => {}
        }
        if self.ops.can_seek() {
            let (offset, whence) = match whence {
                libc::SEEK_CUR => (self.position.saturating_add(offset), libc::SEEK_SET),
                libc::SEEK_SET if offset < 0 => return -1,
                _ => (offset, whence),
            };
            let ret = self.ops.seek(offset, whence, &mut self.position);
            if ret == 0 {
                self.eof = false;
            }
            self.readpos = 0;
            self.writepos = 0;
            return ret;
        }
        // Forward relative seeks are emulated by reading.
        if whence == libc::SEEK_CUR && offset >= 0 {
            let mut left = offset;
            while left > 0 {
                match self.read(left.min(1024) as usize) {
                    Some(b) if !b.is_empty() => left -= b.len() as i64,
                    _ => return -1,
                }
            }
            self.eof = false;
            return 0;
        }
        -1
    }

    /// `_php_stream_tell`.
    pub fn tell(&self) -> i64 {
        self.position
    }

    /// `_php_stream_stat`.
    pub fn stat(&mut self) -> Option<StatInfo> {
        self.ops.stat()
    }

    /// `php_stream_free`: what was written is flushed (always when the
    /// stream had write filters), then `ops->close(stream, 1)`. Whether both
    /// succeeded.
    pub fn close(&mut self, host: &mut dyn Host, write_filters: bool) -> Result<bool, Thrown> {
        let flushed = !(self.was_written || write_filters) || self.flush();
        Ok(self.ops.close(host)? && flushed)
    }

    /// The stream that answers for locks and meta data ([`StreamOps::inner`]).
    /// [`StreamOps::close_runs_code`].
    pub fn close_runs_code(&self) -> bool {
        self.ops.close_runs_code()
    }

    pub fn inner(&self) -> Option<&Value> {
        self.ops.inner()
    }

    /// The unread part of the read buffer, which a filter layer takes over.
    pub fn take_buffered(&mut self) -> Vec<u8> {
        let b = self.readbuf[self.readpos..self.writepos].to_vec();
        self.readpos = 0;
        self.writepos = 0;
        b
    }

    /// [`StreamOps::fd`]
    pub fn fd(&self) -> Option<i32> {
        self.ops.fd()
    }

    /// [`StreamOps::set_blocking`]
    pub fn set_blocking(&mut self, blocking: bool) -> Option<bool> {
        self.ops.set_blocking(blocking)
    }

    /// The library's last error ([`StreamOps::error`]).
    pub fn error(&self) -> Option<i64> {
        self.ops.error()
    }

    /// Take the diagnostics the last operation raised.
    pub fn take_diags(&mut self) -> Vec<(i64, String)> {
        std::mem::take(&mut self.diags)
    }
}
