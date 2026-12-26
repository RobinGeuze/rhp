//! bz2.c's stream: libbz2's `BZFILE` (bzlib.c's stdio interface, which
//! bzip2-sys leaves out) over a duplicate of the inner stream's descriptor.

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};

use bzip2::{Action, Compress, Compression, Decompress, Error, Status};
use rhp_values::Value;

use crate::main::streams::ops::StreamOps;
use crate::{Host, Thrown};

const BZ_OK: i64 = 0;
const BZ_STREAM_END: i64 = 4;
const BZ_IO_ERROR: i64 = -6;
const BZ_UNEXPECTED_EOF: i64 = -7;
/// `BZ_MAX_UNUSED`: what a read takes from the file at a time.
const CHUNK: usize = 5000;

enum Io {
    Read {
        file: File,
        bz: Decompress,
        buf: Vec<u8>,
        /// The unread part of `buf`.
        pos: usize,
        eof: bool,
    },
    Write {
        file: BufWriter<File>,
        bz: Compress,
        out: Vec<u8>,
    },
    Closed,
}

/// `php_bz2_stream_data_t`
pub(super) struct BzStream {
    io: Io,
    /// `bzFile.lastErr`, which `bzerrno` & co. read.
    last_err: i64,
    inner: Option<Value>,
}

/// `bzopen_or_bzdopen`'s mode: whether it writes, the block size, and
/// `BZ2_bzReadOpen`'s `small`.
fn parse_mode(mode: &[u8]) -> (bool, u32, bool) {
    let (mut writing, mut block, mut small) = (false, 9, false);
    for &c in mode {
        match c {
            b'r' => writing = false,
            b'w' => writing = true,
            b's' => small = true,
            b'0'..=b'9' => block = u32::from(c - b'0'),
            _ => {}
        }
    }
    (writing, block.clamp(1, 9), small)
}

/// The descriptor `BZ2_bzopen(path, mode)` opens.
pub(super) fn open_direct(path: &[u8], mode: &[u8]) -> Option<OwnedFd> {
    let flags = if parse_mode(mode).0 {
        libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC
    } else {
        libc::O_RDONLY
    };
    crate::zend::virtual_cwd::open(path, flags | libc::O_CLOEXEC, 0o666).ok()
}

/// Whether `fdopen` in BZ2_bzdopen takes `fd` for what `mode` means to
/// libbz2: any mode without a `w` reads, so `a` on a new file fails.
pub(super) fn fits(fd: &OwnedFd, mode: &[u8]) -> bool {
    // SAFETY: only asks for the flags of an open descriptor.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    match flags & libc::O_ACCMODE {
        libc::O_RDONLY => !parse_mode(mode).0,
        libc::O_WRONLY => parse_mode(mode).0,
        _ => true,
    }
}

impl BzStream {
    pub(super) fn new(fd: OwnedFd, mode: &[u8], inner: Option<Value>) -> BzStream {
        let (writing, block, small) = parse_mode(mode);
        let file = File::from(fd);
        let io = if writing {
            Io::Write {
                file: BufWriter::new(file),
                bz: Compress::new(Compression::new(block), 30),
                out: Vec::with_capacity(CHUNK),
            }
        } else {
            Io::Read {
                file,
                bz: Decompress::new(small),
                buf: Vec::new(),
                pos: 0,
                eof: false,
            }
        };
        BzStream {
            io,
            last_err: BZ_OK,
            inner,
        }
    }

    /// `BZ2_bzRead`: the bytes read and the error it sets.
    fn bz_read(&mut self, into: &mut [u8]) -> (usize, i64) {
        let Io::Read {
            file,
            bz,
            buf,
            pos,
            eof,
        } = &mut self.io
        else {
            return (0, super::BZ_SEQUENCE_ERROR);
        };
        let mut done = 0;
        while done < into.len() {
            if *pos == buf.len() && !*eof {
                buf.resize(CHUNK, 0);
                *pos = 0;
                let n = match read_some(file, buf) {
                    Ok(n) => n,
                    Err(_) => {
                        buf.clear();
                        return (0, BZ_IO_ERROR);
                    }
                };
                buf.truncate(n);
                *eof = n == 0;
            }
            let (used, made) = (bz.total_in(), bz.total_out());
            let status = bz.decompress(&buf[*pos..], &mut into[done..]);
            *pos += (bz.total_in() - used) as usize;
            done += (bz.total_out() - made) as usize;
            match status {
                Ok(Status::StreamEnd) => return (done, BZ_STREAM_END),
                Ok(Status::MemNeeded) => return (0, super::BZ_MEM_ERROR),
                Ok(_) => {}
                Err(e) => return (0, super::err_code(e)),
            }
            if *eof && *pos == buf.len() && done < into.len() {
                return (0, BZ_UNEXPECTED_EOF);
            }
        }
        (done, BZ_OK)
    }

    /// `BZ2_bzWriteClose` and `fclose`.
    fn finish(&mut self) {
        let Io::Write {
            mut file,
            mut bz,
            mut out,
        } = std::mem::replace(&mut self.io, Io::Closed)
        else {
            return;
        };
        // (after an error nothing more is written)
        if self.last_err == BZ_OK {
            loop {
                out.clear();
                let status = bz.compress_vec(&[], &mut out, Action::Finish);
                if file.write_all(&out).is_err() || !matches!(status, Ok(Status::FinishOk)) {
                    break;
                }
            }
        }
        let _ = file.flush();
    }
}

fn read_some(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    loop {
        match file.read(buf) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            r => return r,
        }
    }
}

/// `BZ2_bzWrite`: all of `data` through the compressor to the file.
fn bz_write(
    file: &mut BufWriter<File>,
    bz: &mut Compress,
    out: &mut Vec<u8>,
    data: &[u8],
) -> Result<(), i64> {
    let start = bz.total_in();
    loop {
        let at = (bz.total_in() - start) as usize;
        if at == data.len() {
            return Ok(());
        }
        out.clear();
        bz.compress_vec(&data[at..], out, Action::Run)
            .map_err(|e: Error| super::err_code(e))?;
        file.write_all(out).map_err(|_| BZ_IO_ERROR)?;
    }
}

impl StreamOps for BzStream {
    fn label(&self) -> &'static str {
        "BZip2"
    }

    /// php_bz2iop_read
    fn read(&mut self, buf: &mut [u8], eof: &mut bool, _: &mut Vec<(i64, String)>) -> isize {
        let mut ret = 0;
        while ret < buf.len() {
            // BZ2_bzread
            let (n, err) = if self.last_err == BZ_STREAM_END {
                (0, BZ_STREAM_END)
            } else {
                self.bz_read(&mut buf[ret..])
            };
            self.last_err = err;
            if err < 0 {
                *eof = true;
                return if ret > 0 { ret as isize } else { -1 };
            }
            if n == 0 {
                *eof = true;
                break;
            }
            ret += n;
        }
        ret as isize
    }

    /// php_bz2iop_write
    fn write(&mut self, data: &[u8]) -> isize {
        let r = match &mut self.io {
            Io::Write { file, bz, out } => bz_write(file, bz, out, data),
            _ => Err(super::BZ_SEQUENCE_ERROR),
        };
        self.last_err = r.err().unwrap_or(BZ_OK);
        if r.is_ok() {
            data.len() as isize
        } else {
            -1
        }
    }

    fn error(&self) -> Option<i64> {
        Some(self.last_err)
    }

    /// php_bz2iop_close, which answers EOF whatever happened.
    fn close(&mut self, host: &mut dyn Host) -> Result<bool, Thrown> {
        self.finish();
        self.io = Io::Closed;
        // (the script may have closed the inner stream)
        if let Some(inner) = self.inner.take().filter(|v| host.stream_is_open(v)) {
            host.stream_close(&inner);
        }
        Ok(false)
    }
}

impl Drop for BzStream {
    fn drop(&mut self) {
        self.finish();
    }
}
