//! The bytes of an archive: where they are ([`Source`]), where new ones go
//! ([`Spool`], php's temporary files), and an entry's contents
//! (phar_open_entry_fp). Contents are read as they are used, a piece at a
//! time: php keeps none of them in memory, and neither may count against
//! `memory_limit` here.

use std::io::{self, Read, Write};
use std::rc::Rc;

use super::{zip, Entry, COMPRESSED_BZ2, COMPRESSED_GZ};
use crate::ext::zlib::zraw::ZStream;
use crate::main::streams::stream_errors::{self, Kind};

/// Where an archive's bytes are. php keeps only the manifest in memory and
/// reads an entry from the open file when it is used (`phar->fp`), so a
/// phar on disk is read the same way here: holding the whole archive (30 MB
/// for phpstan.phar) would count against `memory_limit` where php's doesn't.
pub(super) enum Source {
    /// An archive read through a stream wrapper.
    Mem(Vec<u8>),
    /// A plain file, kept open; `len` is its size when it was opened.
    File { file: std::fs::File, len: usize },
}

/// Read size for scanning and hashing a file-backed archive.
const CHUNK: usize = 64 * 1024;

impl Source {
    /// Open a plain file as an archive source.
    pub fn open(path: &[u8]) -> Option<Source> {
        let file = std::fs::File::open(crate::zend::virtual_cwd::os_path(path)).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Source::File {
            file,
            len: usize::try_from(meta.len()).ok()?,
        })
    }

    /// What phar_open_from_fp tells the kind of archive from.
    pub fn head(&self) -> Vec<u8> {
        self.read_at(0, self.len().min(512))
            .map(|h| h.into_owned())
            .unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        match self {
            Source::Mem(d) => d.len(),
            Source::File { len, .. } => *len,
        }
    }

    /// The `len` bytes at `off`, or None past the end.
    pub fn read_at(&self, off: usize, len: usize) -> Option<std::borrow::Cow<'_, [u8]>> {
        use std::borrow::Cow;
        let end = off.checked_add(len)?;
        match self {
            Source::Mem(d) => d.get(off..end).map(Cow::Borrowed),
            Source::File { file, len: total } => {
                if end > *total {
                    return None;
                }
                use std::os::unix::fs::FileExt;
                let mut buf = vec![0u8; len];
                file.read_exact_at(&mut buf, off as u64).ok()?;
                Some(Cow::Owned(buf))
            }
        }
    }

    /// Feed the first `end` bytes to `f`, a chunk at a time.
    pub fn for_each_chunk(&self, end: usize, mut f: impl FnMut(&[u8])) -> Option<()> {
        match self {
            Source::Mem(d) => f(d.get(..end)?),
            Source::File { .. } => {
                let mut off = 0;
                while off < end {
                    let n = CHUNK.min(end - off);
                    f(&self.read_at(off, n)?);
                    off += n;
                }
            }
        }
        Some(())
    }

    /// Offset of the first `needle` in any case (php_memnistr; php scans the
    /// stub in chunks too).
    pub fn find(&self, needle: &[u8]) -> Option<usize> {
        match self {
            Source::Mem(d) => d
                .windows(needle.len())
                .position(|w| w.eq_ignore_ascii_case(needle)),
            Source::File { len, .. } => {
                let mut off = 0;
                while off < *len {
                    let n = (CHUNK + needle.len()).min(len - off);
                    let buf = self.read_at(off, n)?;
                    if let Some(i) = buf
                        .windows(needle.len())
                        .position(|w| w.eq_ignore_ascii_case(needle))
                    {
                        return Some(off + i);
                    }
                    if off + n >= *len {
                        return None;
                    }
                    off += CHUNK;
                }
                None
            }
        }
    }
}

impl Source {
    /// The `len` bytes at `off`, as far as they are there.
    pub fn reader(&self, off: usize, len: usize) -> SourceReader<'_> {
        let end = off.saturating_add(len).min(self.len());
        SourceReader {
            src: self,
            pos: off.min(end),
            end,
        }
    }

    /// Writes the `len` bytes at `off` to `out`, as far as they are there.
    pub fn copy(&self, off: usize, len: usize, out: &mut dyn Write) -> io::Result<u64> {
        io::copy(&mut self.buffered(off, len), out)
    }

    fn buffered(&self, off: usize, len: usize) -> io::BufReader<SourceReader<'_>> {
        io::BufReader::with_capacity(CHUNK.min(len.max(512)), self.reader(off, len))
    }

    /// The crc32 of the `len` bytes at `off`.
    fn crc32(&self, off: usize, len: usize) -> u32 {
        let mut crc = flate2::Crc::new();
        let mut from = self.reader(off, len);
        let mut buf = vec![0; CHUNK.min(len)];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            crc.update(&buf[..n]);
        }
        crc.sum()
    }
}

/// Part of a [`Source`].
pub(super) struct SourceReader<'a> {
    src: &'a Source,
    pos: usize,
    end: usize,
}

impl Read for SourceReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.end - self.pos);
        let n = match self.src {
            Source::Mem(d) => {
                buf[..n].copy_from_slice(&d[self.pos..self.pos + n]);
                n
            }
            Source::File { file, .. } => {
                std::os::unix::fs::FileExt::read_at(file, &mut buf[..n], self.pos as u64)?
            }
        };
        self.pos += n;
        Ok(n)
    }
}

/// What a [`Spool`] holds before it goes to a file (as php://temp).
const IN_MEMORY: usize = 2 * 1024 * 1024;

/// Bytes that are collected, in a temporary file once they are many.
#[derive(Default)]
pub(super) struct Spool {
    mem: Vec<u8>,
    file: Option<std::fs::File>,
    len: usize,
}

impl Spool {
    pub fn len(&self) -> usize {
        self.len
    }

    /// Takes back what was written behind the first `len` bytes.
    pub fn truncate(&mut self, len: usize) -> io::Result<()> {
        use std::io::Seek;
        self.len = len;
        match &mut self.file {
            None => self.mem.truncate(len),
            Some(f) => {
                f.set_len(len as u64)?;
                f.seek(io::SeekFrom::Start(len as u64))?;
            }
        }
        Ok(())
    }

    /// What was written, to be read.
    pub fn view(&self) -> io::Result<Source> {
        Ok(match &self.file {
            None => Source::Mem(self.mem.clone()),
            Some(f) => Source::File {
                file: f.try_clone()?,
                len: self.len,
            },
        })
    }

    pub fn into_source(self) -> Source {
        match self.file {
            None => Source::Mem(self.mem),
            Some(file) => Source::File {
                file,
                len: self.len,
            },
        }
    }
}

impl Write for Spool {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.file.is_none() && self.len + data.len() > IN_MEMORY {
            let fd = crate::ext::standard::streamsfuncs::tmpfile()
                .ok_or_else(|| io::Error::other("no temporary file"))?;
            let mut file = std::fs::File::from(fd);
            file.write_all(&std::mem::take(&mut self.mem))?;
            self.file = Some(file);
        }
        match &mut self.file {
            None => self.mem.extend_from_slice(data),
            Some(f) => f.write_all(data)?,
        }
        self.len += data.len();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Copies `from`; whether it ended well: a decoder may have failed, which
/// for data that just stops is no error (php's filters pass on what there
/// is).
fn drain(from: &mut dyn Read, out: &mut Spool) -> io::Result<bool> {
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
fn inflate_file(mut packed: impl Read, out: &mut Spool) -> io::Result<bool> {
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
fn filter_notice(flag: u32) {
    let what: &[u8] = match flag {
        COMPRESSED_GZ => b"zlib: data error",
        _ => b"bzip2 decompression failed",
    };
    stream_errors::push_kind(Kind::Docref, crate::E_NOTICE, what.to_vec());
}

/// phar_open_from_fp: a file that is gzip or bzip2 as a whole is
/// decompressed first (php does so at most twice); its compression comes
/// back with it.
/// `notice`: whether to queue the stream filter's own notice.
pub(super) fn unpack(mut src: Source, path: &[u8], notice: bool) -> Result<(Source, u32), String> {
    let name = || shown(path);
    let mut compression = 0;
    for left in (0..3).rev() {
        // (php takes a read that is shorter than the token for a truncated
        // file, whatever is in it)
        if src.len() < super::HALT.len() {
            return Err(format!(
                "internal corruption of phar \"{}\" (truncated entry)",
                name()
            ));
        }
        let head = src.head();
        let (kind, flag) = if head.starts_with(b"\x1f\x8b\x08") {
            ("gzipped", COMPRESSED_GZ)
        } else if head.starts_with(b"BZh") {
            ("bzipped", COMPRESSED_BZ2)
        } else {
            break;
        };
        let packed = src.buffered(0, src.len());
        let mut out = Spool::default();
        let done = if flag == COMPRESSED_GZ {
            inflate_file(packed, &mut out)
        } else {
            drain(&mut bzip2::bufread::BzDecoder::new(packed), &mut out)
        };
        if !matches!(done, Ok(true)) {
            if notice {
                filter_notice(flag);
            }
            return Err(format!(
                "unable to decompress {kind} phar archive \"{}\" to temporary file",
                name()
            ));
        }
        if left == 0 {
            return Err(format!(
                "unable to decompress {kind} phar archive \"{}\"",
                name()
            ));
        }
        src = out.into_source();
        compression = flag;
    }
    Ok((src, compression))
}

/// An entry's contents, unpacked.
pub(super) struct Contents {
    src: Rc<Source>,
    pub offset: usize,
    pub len: usize,
}

impl Contents {
    /// The `len` bytes at `offset` of `src`, or as many of them as there
    /// are.
    pub fn of(src: &Rc<Source>, offset: usize, len: usize) -> Contents {
        let end = offset.saturating_add(len).min(src.len());
        Contents {
            src: src.clone(),
            offset: offset.min(end),
            len: end - offset.min(end),
        }
    }

    /// All of them.
    pub fn read(&self) -> Vec<u8> {
        self.src
            .read_at(self.offset, self.len)
            .map(|c| c.into_owned())
            .unwrap_or_default()
    }

    /// What there is at `pos` for `buf`; how much.
    pub fn read_at(&self, pos: usize, buf: &mut [u8]) -> usize {
        let left = self.len.saturating_sub(pos);
        let mut from = self.src.reader(self.offset + pos, left.min(buf.len()));
        from.read(buf).unwrap_or(0)
    }

    /// Them in a place of their own.
    pub fn detach(self) -> io::Result<Contents> {
        let mut out = Spool::default();
        self.copy(&mut out)?;
        Ok(Contents {
            len: out.len(),
            src: Rc::new(out.into_source()),
            offset: 0,
        })
    }

    pub fn copy(&self, out: &mut dyn Write) -> io::Result<u64> {
        self.src.copy(self.offset, self.len, out)
    }

    pub fn crc32(&self) -> u32 {
        self.src.crc32(self.offset, self.len)
    }

    /// What is written of an entry with these contents that is compressed
    /// as `flag` says.
    pub fn pack(&self, flag: u32, out: &mut dyn Write) -> io::Result<()> {
        match flag {
            COMPRESSED_GZ => deflate(&self.src, self.offset, self.len, -15, out),
            COMPRESSED_BZ2 => bzip(&self.src, self.offset, self.len, out),
            _ => self.copy(out).map(|_| ()),
        }
    }
}

/// The compressed file with the contents `src`.
pub(super) fn pack_file(src: &Source, flag: u32, out: &mut dyn Write) -> io::Result<()> {
    match flag {
        COMPRESSED_GZ => deflate(src, 0, src.len(), 31, out),
        _ => bzip(src, 0, src.len(), out),
    }
}

fn bzip(src: &Source, off: usize, len: usize, out: &mut dyn Write) -> io::Result<()> {
    let mut packer = bzip2::write::BzEncoder::new(out, bzip2::Compression::new(9));
    src.copy(off, len, &mut packer)?;
    packer.finish().map(|_| ())
}

/// The zlib.deflate filter: level -1, memory level 9.
fn deflate(
    src: &Source,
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

/// How phar_open_entry_fp is to look at an entry.
#[derive(Clone, Copy)]
pub(super) struct Check {
    /// The crc32 of an entry that is not compressed too, as `phar://` does.
    pub crc: bool,
    /// Whether the entry has a crc32 (a tar's has none).
    pub summed: bool,
    /// Whether to queue the notice of the filter.
    pub notice: bool,
}

/// phar_open_entry_fp: the contents of the entry `name`, `e`, of the
/// archive `path`, or what is wrong with it.
pub(super) fn open_entry(
    src: &Rc<Source>,
    path: &[u8],
    name: &[u8],
    e: &Entry,
    check: Check,
) -> Result<Contents, String> {
    let mut offset = e.offset;
    if let Some(header) = e.header {
        offset = zip::check_local(src, path, name, e, header)?;
    }
    let corrupt = |what: &str| {
        format!(
            "phar error: internal corruption of phar \"{}\" ({what} on file \"{}\")",
            shown(path),
            shown(name)
        )
    };
    let flag = e.flags & (COMPRESSED_GZ | COMPRESSED_BZ2);
    let contents = if flag == 0 {
        // (a link to nothing, and what php has lost)
        if offset >= super::LOST {
            return Err(String::new());
        }
        Contents::of(src, offset, e.stored())
    } else {
        let mut out = Spool::default();
        if e.usize_ != 0 {
            let packed = src.buffered(offset, e.csize);
            let done = if flag & COMPRESSED_GZ != 0 {
                drain(&mut flate2::bufread::DeflateDecoder::new(packed), &mut out)
            } else {
                drain(&mut bzip2::bufread::BzDecoder::new(packed), &mut out)
            };
            if check.notice && !matches!(done, Ok(true)) {
                filter_notice(flag);
            }
        }
        if out.len() != e.usize_ {
            return Err(corrupt("actual filesize mismatch"));
        }
        Contents {
            len: out.len(),
            src: Rc::new(out.into_source()),
            offset: 0,
        }
    };
    if check.summed && (flag != 0 || check.crc) && contents.crc32() != e.crc32 {
        return Err(corrupt("crc32 mismatch"));
    }
    Ok(contents)
}

/// Contents that are in memory.
pub(super) fn in_memory(data: Vec<u8>) -> Contents {
    Contents {
        len: data.len(),
        src: Rc::new(Source::Mem(data)),
        offset: 0,
    }
}
