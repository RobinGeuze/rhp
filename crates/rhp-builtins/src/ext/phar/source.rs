//! The bytes of archives and their entries: php_stream as ext/phar uses it
//! ([`Stream`]: the archive's file or a temporary one, always read and
//! written at a given place), the filters that phar puts on them, and names
//! in messages. Contents are read as they are used, a piece at a time: php
//! keeps none of them in memory, and neither may count against
//! `memory_limit` here.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::rc::Rc;

use super::{COMPRESSED_BZ2, COMPRESSED_GZ};
use crate::ext::zlib::zraw::ZStream;
use crate::main::streams::plain_wrapper;
use crate::main::streams::stream_errors::{self, Kind};

/// Read size for scanning and hashing.
const CHUNK: usize = 64 * 1024;

/// What a temporary stream holds before it goes to a file. (Every entry
/// that was written has one, so it is less than php://temp's.)
const IN_MEMORY: usize = 256 * 1024;

/// `php_stream *`, which entries and archives share.
pub(super) type Fp = Rc<Stream>;

pub(super) struct Stream(RefCell<Store>);

enum Store {
    Mem(Vec<u8>),
    /// php_stream_fopen_tmpfile(), and how much is in it.
    Temp(File, usize),
    /// The archive itself.
    File(File),
}

impl Stream {
    /// php_stream_fopen_tmpfile()
    pub fn temp() -> Fp {
        Stream::of(Vec::new())
    }

    pub fn of(data: Vec<u8>) -> Fp {
        Rc::new(Stream(RefCell::new(Store::Mem(data))))
    }

    /// The plain file `path`, "rb".
    pub fn open(path: &[u8]) -> Option<Fp> {
        let file = File::open(crate::zend::virtual_cwd::os_path(path)).ok()?;
        // (php opens a directory, and fails to read it)
        file.metadata().ok().filter(|m| m.is_file())?;
        Some(Rc::new(Stream(RefCell::new(Store::File(file)))))
    }

    /// The plain file `path`, "w+b"; without `cut` it keeps what it has.
    pub fn create(path: &[u8], cut: bool) -> io::Result<Fp> {
        let cut = if cut { libc::O_TRUNC } else { 0 };
        let flags = libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC | cut;
        let fd = crate::zend::virtual_cwd::open(path, flags, 0o666)?;
        Ok(Rc::new(Stream(RefCell::new(Store::File(File::from(fd))))))
    }

    pub fn len(&self) -> usize {
        match &*self.0.borrow() {
            Store::Mem(d) => d.len(),
            Store::Temp(_, len) => *len,
            Store::File(f) => f.metadata().map_or(0, |m| m.len() as usize),
        }
    }

    /// What there is at `pos` for `buf`; how much.
    pub fn read_at(&self, pos: usize, buf: &mut [u8]) -> usize {
        let mut done = 0;
        while done < buf.len() {
            let n = match &*self.0.borrow() {
                Store::Mem(d) => {
                    let from = d.get(pos + done..).unwrap_or_default();
                    let n = from.len().min(buf.len() - done);
                    buf[done..done + n].copy_from_slice(&from[..n]);
                    n
                }
                Store::Temp(f, _) | Store::File(f) => {
                    match f.read_at(&mut buf[done..], (pos + done) as u64) {
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        n => n.unwrap_or(0),
                    }
                }
            };
            if n == 0 {
                break;
            }
            done += n;
        }
        done
    }

    /// The `len` bytes at `pos`, if they are all there.
    pub fn read(&self, pos: usize, len: usize) -> Option<Vec<u8>> {
        // (a length in a broken file may be anything)
        if len > CHUNK && pos.checked_add(len)? > self.len() {
            return None;
        }
        let mut buf = vec![0; len];
        (self.read_at(pos, &mut buf) == len).then_some(buf)
    }

    /// The `len` bytes at `pos`, as many of them as there are.
    pub fn read_some(&self, pos: usize, len: usize) -> Vec<u8> {
        let mut buf = vec![0; len.min(self.len().saturating_sub(pos))];
        let n = self.read_at(pos, &mut buf);
        buf.truncate(n);
        buf
    }

    pub fn write_at(&self, pos: usize, data: &[u8]) -> io::Result<()> {
        self.put(pos, data).map_err(|(_, e)| e)
    }

    /// php_stream_write(): with a notice for what a file does not take.
    pub fn write_noting(&self, pos: usize, data: &[u8]) -> io::Result<()> {
        self.put(pos, data).map_err(|(left, e)| {
            plain_wrapper::write_failed(left, e.raw_os_error().unwrap_or(libc::EBADF));
            e
        })
    }

    /// Writes `data` at `pos`; if that fails, how much was left and why.
    fn put(&self, pos: usize, data: &[u8]) -> Result<(), (usize, io::Error)> {
        let all = |e| (data.len(), e);
        let mut store = self.0.borrow_mut();
        if let Store::Mem(d) = &mut *store {
            let end = pos + data.len();
            // (a file that is too large is to fail as php's does)
            if end <= d.len() || end <= IN_MEMORY && end <= largest_file() {
                if d.len() < end {
                    d.resize(end, 0);
                }
                d[pos..end].copy_from_slice(data);
                return Ok(());
            }
            let fd = crate::ext::standard::streamsfuncs::tmpfile()
                .ok_or_else(|| all(io::Error::other("no temporary file")))?;
            let file = File::from(fd);
            file.write_all_at(d, 0).map_err(all)?;
            let len = d.len();
            *store = Store::Temp(file, len);
        }
        match &mut *store {
            Store::Mem(_) => {}
            Store::Temp(f, len) => {
                write_all(f, data, pos)?;
                *len = (*len).max(pos + data.len());
            }
            Store::File(f) => write_all(f, data, pos)?,
        }
        Ok(())
    }

    /// Behind what there is.
    pub fn append(&self, data: &[u8]) -> io::Result<()> {
        self.write_at(self.len(), data)
    }

    /// Puts all of `new` in place of what this file has. It grows first:
    /// that is what fails on a full disk, and leaves it as it was.
    pub fn replace(&self, new: &Stream) -> io::Result<()> {
        let (old_len, len) = (self.len(), new.len());
        let Store::File(file) = &*self.0.borrow() else {
            return Err(io::Error::other("not a file"));
        };
        let put = |from: usize, to: usize| {
            let mut out = FileAt(file, from as u64);
            let n = io::copy(&mut new.buffered(from, to - from), &mut out)?;
            match n as usize == to - from {
                true => Ok(()),
                false => Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
            }
        };
        if len > old_len {
            put(old_len, len).inspect_err(|_| {
                let _ = file.set_len(old_len as u64);
            })?;
        }
        put(0, len.min(old_len))?;
        match len < old_len {
            true => file.set_len(len as u64),
            false => Ok(()),
        }
    }

    /// php_stream_truncate_set_size(stream, 0)
    pub fn clear(&self) {
        match &mut *self.0.borrow_mut() {
            Store::Mem(d) => d.clear(),
            Store::Temp(f, len) => {
                let _ = f.set_len(0);
                *len = 0;
            }
            Store::File(f) => {
                let _ = f.set_len(0);
            }
        }
    }

    /// The `len` bytes at `pos`, as far as they are there.
    pub fn reader(&self, pos: usize, len: usize) -> Reader<'_> {
        let end = pos.saturating_add(len);
        Reader {
            src: self,
            pos,
            end,
        }
    }

    fn buffered(&self, pos: usize, len: usize) -> io::BufReader<Reader<'_>> {
        io::BufReader::with_capacity(CHUNK.min(len.max(512)), self.reader(pos, len))
    }

    /// php_stream_copy_to_stream_ex: the `len` bytes at `pos`, as far as
    /// they are there, behind what is in `out`; how many.
    pub fn copy(&self, pos: usize, len: usize, out: &Stream) -> io::Result<usize> {
        let mut to = Append::new(out);
        io::copy(&mut self.buffered(pos, len), &mut to).map(|n| n as usize)
    }

    /// Feeds the first `end` bytes to `f`, a chunk at a time.
    pub fn for_each_chunk(&self, end: usize, mut f: impl FnMut(&[u8])) {
        let mut from = self.reader(0, end);
        let mut buf = vec![0; CHUNK.min(end)];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            f(&buf[..n]);
        }
    }

    /// The crc32 of the `len` bytes at `pos`.
    pub fn crc32(&self, pos: usize, len: usize) -> u32 {
        let mut crc = flate2::Crc::new();
        let mut from = self.reader(pos, len);
        let mut buf = vec![0; CHUNK.min(len)];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            crc.update(&buf[..n]);
        }
        crc.sum()
    }
}

/// Writes all of `data` at `pos`; if that fails, how much was left and why.
fn write_all(file: &File, data: &[u8], pos: usize) -> Result<(), (usize, io::Error)> {
    let mut done = 0;
    while done < data.len() {
        let left = data.len() - done;
        match file.write_at(&data[done..], (pos + done) as u64) {
            Ok(0) => return Err((left, io::ErrorKind::WriteZero.into())),
            Ok(n) => done += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err((left, e)),
        }
    }
    Ok(())
}

/// Writes to a file from this place on.
struct FileAt<'a>(&'a File, u64);

impl Write for FileAt<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = self.0.write_at(data, self.1)?;
        self.1 += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// RLIMIT_FSIZE
fn largest_file() -> usize {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    match unsafe { libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit) } {
        0 => usize::try_from(limit.rlim_cur).unwrap_or(usize::MAX),
        _ => usize::MAX,
    }
}

/// Part of a [`Stream`].
pub(super) struct Reader<'a> {
    src: &'a Stream,
    pos: usize,
    end: usize,
}

impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.end.saturating_sub(self.pos));
        let n = self.src.read_at(self.pos, &mut buf[..n]);
        self.pos += n;
        Ok(n)
    }
}

/// Writes behind what is in a [`Stream`].
pub(super) struct Append<'a> {
    to: &'a Stream,
    pos: usize,
}

impl Append<'_> {
    pub fn new(to: &Stream) -> Append<'_> {
        Append { to, pos: to.len() }
    }
}

impl Write for Append<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.to.write_at(self.pos, data)?;
        self.pos += data.len();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Copies `from`; whether it ended well: a decoder may have failed, which
/// for data that just stops is no error (php's filters pass on what there
/// is).
fn drain(from: &mut dyn Read, out: &mut dyn Write) -> io::Result<bool> {
    let mut buf = vec![0; CHUNK];
    loop {
        match from.read(&mut buf) {
            Ok(0) => return Ok(true),
            Ok(n) => out.write_all(&buf[..n])?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Ok(e.kind() == io::ErrorKind::UnexpectedEof),
        }
    }
}

/// The zlib.inflate filter for a gzip file: what follows its end is passed
/// over.
fn inflate_file(mut packed: impl Read, out: &mut dyn Write) -> io::Result<bool> {
    // MAX_WBITS + 32, Z_SYNC_FLUSH, Z_STREAM_END, Z_BUF_ERROR
    let mut z = ZStream::inflate_init(47).map_err(|_| io::Error::other("inflateInit2"))?;
    let mut input = vec![0; CHUNK];
    let mut plain = vec![0; CHUNK];
    loop {
        let n = packed.read(&mut input)?;
        if n == 0 {
            return Ok(true);
        }
        z.set_io(&input[..n], &mut plain);
        loop {
            let status = z.run(2);
            let left = z.avail_out();
            out.write_all(&plain[..plain.len() - left])?;
            match status {
                1 => return Ok(true),
                0 | -5 => {}
                _ => return Ok(false),
            }
            if left != 0 {
                break;
            }
            z.set_out(&mut plain, 0);
        }
    }
}

/// The notice of the stream filter that met broken data.
pub(super) fn filter_notice(flag: u32) {
    let what: &[u8] = match flag {
        COMPRESSED_GZ => b"zlib: data error",
        _ => b"bzip2 decompression failed",
    };
    stream_errors::push_kind(Kind::Docref, crate::E_NOTICE, what.to_vec());
}

/// phar_open_from_fp: a file that is gzip or bzip2 as a whole is
/// decompressed first (php does so at most twice); its compression comes
/// back with it.
pub(super) fn unpack(mut fp: Fp, fname: &[u8]) -> Result<(Fp, u32), String> {
    let mut compression = 0;
    for left in (0..3).rev() {
        // (php takes a read that is shorter than the token for a truncated
        // file, whatever is in it)
        let len = fp.len();
        if len < super::HALT.len() {
            return Err(format!(
                "internal corruption of phar \"{}\" (truncated entry)",
                shown(fname)
            ));
        }
        let head = fp.read_some(0, 3);
        let (kind, flag) = match &head[..] {
            b"\x1f\x8b\x08" => ("gzipped", COMPRESSED_GZ),
            b"BZh" => ("bzipped", COMPRESSED_BZ2),
            _ => break,
        };
        let out = Stream::temp();
        if !inflate(&fp, 0, len, flag, true, &out) {
            return Err(format!(
                "unable to decompress {kind} phar archive \"{}\" to temporary file",
                shown(fname)
            ));
        }
        if left == 0 {
            return Err(format!(
                "unable to decompress {kind} phar archive \"{}\"",
                shown(fname)
            ));
        }
        fp = out;
        compression = flag << 8;
    }
    Ok((fp, compression))
}

/// Copies `len` bytes at `pos` of `src` through zlib.inflate or
/// bzip2.decompress (`flag`) behind what is in `out`: a whole file or the
/// contents of an entry. False after the filter's notice when it fails.
pub(super) fn inflate(
    src: &Stream,
    pos: usize,
    len: usize,
    flag: u32,
    file: bool,
    out: &Stream,
) -> bool {
    let packed = src.buffered(pos, len);
    let mut out = Append::new(out);
    let done = match (flag, file) {
        (COMPRESSED_GZ, true) => inflate_file(packed, &mut out),
        (COMPRESSED_GZ, false) => {
            drain(&mut flate2::bufread::DeflateDecoder::new(packed), &mut out)
        }
        _ => drain(&mut bzip2::bufread::BzDecoder::new(packed), &mut out),
    };
    let sound = matches!(done, Ok(true));
    if !sound {
        filter_notice(flag);
    }
    sound
}

/// Copies `len` bytes at `pos` of `src` through zlib.deflate or
/// bzip2.compress (`flag`) behind what is in `out`: a whole file, with the
/// header of gzip, or the contents of an entry.
pub(super) fn pack(
    src: &Stream,
    pos: usize,
    len: usize,
    flag: u32,
    file: bool,
    out: &Stream,
) -> io::Result<()> {
    let mut out = Append::new(out);
    match flag {
        COMPRESSED_GZ => deflate(src, pos, len, if file { 31 } else { -15 }, &mut out),
        _ => bzip(src, pos, len, &mut out),
    }
}

fn bzip(src: &Stream, off: usize, len: usize, out: &mut dyn Write) -> io::Result<()> {
    // (PHP_BZ2_FILTER_DEFAULT_BLOCKSIZE)
    let mut packer = bzip2::write::BzEncoder::new(out, bzip2::Compression::new(4));
    io::copy(&mut src.buffered(off, len), &mut packer)?;
    packer.finish().map(|_| ())
}

/// The zlib.deflate filter: level -1, memory level 9.
fn deflate(
    src: &Stream,
    off: usize,
    len: usize,
    window_bits: i64,
    out: &mut dyn Write,
) -> io::Result<()> {
    const FINISH: i64 = 4;
    let mut z = ZStream::deflate_init(-1, window_bits, 9, 0)
        .map_err(|_| io::Error::other("deflateInit2"))?;
    let mut from = src.reader(off, len);
    let mut input = vec![0; CHUNK];
    let mut packed = vec![0; CHUNK];
    loop {
        let n = from.read(&mut input)?;
        let flush = if n == 0 { FINISH } else { 0 };
        z.set_io(&input[..n], &mut packed);
        loop {
            z.run(flush);
            let left = z.avail_out();
            out.write_all(&packed[..packed.len() - left])?;
            if left != 0 {
                break;
            }
            z.set_out(&mut packed, 0);
        }
        if n == 0 {
            return Ok(());
        }
    }
}

/// The bytes of a file as text for a message: one that is not UTF-8 stands
/// as a character that [`raw`] makes a byte again.
pub(super) fn shown(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(
            chunk
                .invalid()
                .iter()
                .filter_map(|&b| char::from_u32(RAW + u32::from(b))),
        );
    }
    out
}

/// In the last private plane.
const RAW: u32 = 0x10_FE00;

/// The bytes of a message with names that [`shown`] made.
pub(super) fn raw(msg: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(msg.len());
    for c in msg.chars() {
        match (c as u32).checked_sub(RAW) {
            Some(b @ 0..=0xFF) => out.push(b as u8),
            _ => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}
