//! phar.c: opening archives, and reading and writing those in phar's own
//! format, `[stub] [manifest] [file data] [signature]`, little-endian except
//! for the 2-byte API version. The stub is PHP that ends in
//! `__HALT_COMPILER();`, and the manifest begins just after it.

use std::cell::RefCell;
use std::rc::Rc;

use super::model::{limited, s, Archive, ArchiveRef, Entry, FpType, Meta, Phar, Why};
use super::path::Ext;
use super::source::{self, Fp, Stream};
use super::{sig, tar, COMPRESSED, COMPRESSED_BZ2, COMPRESSED_GZ, HALT, WHOLE, WHOLE_GZ};
use crate::main::streams::plain_wrapper;
use crate::main::streams::stream_errors::{self, Code, StreamError};
use crate::zend::virtual_cwd::{self, expand_filepath};

/// PHAR_HDR_SIGNATURE
const SIGNED: u32 = 0x1_0000;
/// PHAR_API_VER_MASK, PHAR_API_MIN_READ, PHAR_API_MIN_DIR
const API_MASK: u16 = 0xFFF0;
const API_MIN_READ: u16 = 0x1000;
const API_MIN_DIR: u16 = 0x1110;
/// PHAR_API_VERSION, PHAR_API_VERSION_NODIR
const API: u16 = 0x1110;
const API_NODIR: u16 = 0x1100;

pub(super) const USE: &str =
    "is not a phar archive. Use PharData::__construct() for a standard zip or tar archive";

pub(super) fn now() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as u32)
}

/// The numbers at the front of `data`.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

/// php_stristr for `__HALT_COMPILER();`: where it ends.
pub(super) fn end_of_stub(stub: &[u8]) -> Option<usize> {
    let mut windows = stub.windows(HALT.len());
    let at = windows.position(|w| w.eq_ignore_ascii_case(HALT))?;
    Some(at + HALT.len())
}

/// php_stream_open_wrapper(fname, "w+b", REPORT_ERRORS)
pub(super) fn create(fname: &[u8]) -> Option<Fp> {
    open_created(fname, true)
}

/// [`create`]; `cut`: a file that is there is emptied.
fn open_created(fname: &[u8], cut: bool) -> Option<Fp> {
    let created = match crate::main::fopen_wrappers::check_queued(fname, true) {
        true => Stream::create(fname, cut),
        false => Err(std::io::Error::from_raw_os_error(libc::EPERM)),
    };
    let e = match created {
        Ok(fp) => return Some(fp),
        Err(e) => e,
    };
    // (php's open reports ENOTDIR as ENOENT)
    let errno = match e.raw_os_error() {
        Some(libc::ENOTDIR) => libc::ENOENT,
        e => e.unwrap_or(0),
    };
    let why = crate::main::streams::strerror(errno);
    stream_errors::push(StreamError::warning(
        Code::OpenFailed,
        "plainfile",
        format!("Failed to open stream: {why}"),
    ));
    None
}

/// How [`write_file`] failed.
enum Unwritten {
    /// The archive's file does not open.
    Unopened,
    /// It does not take the data, and has what it had.
    Full,
}

/// Puts the new archive `newfile` into the archive's file, compressed as a
/// whole if `flags` say so. What is open of the archive then: that file, or
/// `newfile` if it is compressed.
///
/// php cuts the file off and copies, and does not notice when that fails; as
/// it has written a temporary file by then, that takes another file system.
/// Here the temporary file may be memory, so this may be the first write
/// that finds the disk full: see [`Stream::replace`].
fn write_file(newfile: Fp, fname: &[u8], flags: u32) -> Result<Fp, Unwritten> {
    let new = !virtual_cwd::os_path(fname).exists();
    let file = open_created(fname, false).ok_or(Unwritten::Unopened)?;
    let len = newfile.len();
    let packed = match flags & WHOLE {
        0 => Ok(newfile.clone()),
        f => {
            let packed = Stream::temp();
            let comp = match f & WHOLE_GZ {
                0 => COMPRESSED_BZ2,
                _ => COMPRESSED_GZ,
            };
            source::pack(&newfile, 0, len, comp, true, &packed).map(|()| packed)
        }
    };
    if packed.and_then(|packed| file.replace(&packed)).is_err() {
        if new {
            // (of a symlink, what it leads to)
            let made = std::fs::canonicalize(virtual_cwd::os_path(fname));
            let _ = made.and_then(std::fs::remove_file);
        }
        return Err(Unwritten::Full);
    }
    Ok(if flags & WHOLE == 0 { file } else { newfile })
}

impl Phar {
    /// phar_open_parsed_phar: the archive if it is open already. `Err` is
    /// empty when it is not.
    fn open_parsed(
        &self,
        fname: &[u8],
        alias: Option<&[u8]>,
        is_data: bool,
    ) -> Result<ArchiveRef, Why> {
        let phar = self.get_archive(fname, alias)?;
        if alias.is_some() && phar.borrow().fname != fname {
            return Err(Why::new());
        }
        let p = phar.borrow();
        // prevent any ".phar" without a stub getting through
        if !is_data
            && p.halt_offset == 0
            && !p.is_brandnew
            && (p.is_tar || p.is_zip)
            && self.readonly()
            && !p.manifest.contains(b".phar/stub.php")
        {
            return Err(format!("'{}' {USE}", s(fname)));
        }
        drop(p);
        Ok(phar)
    }

    /// phar_open_or_create_filename: a Phar or PharData object's archive.
    pub(super) fn open_or_create(
        &self,
        fname: &[u8],
        alias: Option<&[u8]>,
        is_data: bool,
    ) -> Result<ArchiveRef, Why> {
        let executable = u8::from(!is_data);
        let mut found = self.detect_ext(fname, executable, 0, true);
        if !matches!(found, Ext::Found(..)) {
            found = self.detect_ext(fname, executable, 1, true);
        }
        let ext = match found {
            Ext::Found(from, to) => &fname[from..to],
            Ext::Url => return Err(format!("Cannot create a phar archive from a URL like \"{}\". Phar objects can only be created from local files", s(fname))),
            _ => return Err(format!("Cannot create phar '{}', file extension (or combination) not recognised or the directory does not exist", s(fname))),
        };
        match self.open_parsed(fname, alias, is_data) {
            Ok(phar) => {
                let mut p = phar.borrow_mut();
                let own = p.is_tar || p.is_zip;
                if p.is_data && !own {
                    return Err(format!("Cannot open '{}' as a PharData object. Use Phar::__construct() for executable archives", s(fname)));
                }
                let readonly = self.readonly();
                if readonly && !p.is_data && own && !p.manifest.contains(b".phar/stub.php") {
                    return Err(format!("'{}' {USE}", s(fname)));
                }
                if !readonly || p.is_data {
                    p.is_writeable = true;
                }
                drop(p);
                return Ok(phar);
            }
            Err(why) if !why.is_empty() => return Err(why),
            Err(_) => {}
        }
        let like = |what: &[u8]| {
            let at = ext.iter().position(|&b| b == what[0]);
            ext.len() > 3 && at.is_some_and(|at| ext[at..].starts_with(what))
        };
        if like(b"zip") {
            // phar_open_or_create_zip
            let phar = self.create_or_parse(fname, alias, is_data)?;
            let mut p = phar.borrow_mut();
            p.is_data = is_data;
            if !p.is_zip && !p.is_brandnew {
                return Err(format!("phar zip error: phar \"{}\" already exists as a regular phar and must be deleted from disk prior to creating as a zip-based phar", s(fname)));
            }
            p.is_zip = true;
            if p.is_brandnew {
                p.is_tar = false;
            }
            drop(p);
            return Ok(phar);
        }
        if like(b"tar") {
            // phar_open_or_create_tar
            let phar = self.create_or_parse(fname, alias, is_data)?;
            let mut p = phar.borrow_mut();
            p.is_data = is_data;
            if !p.is_tar && !p.is_brandnew {
                return Err(format!("phar tar error: \"{}\" already exists as a regular phar and must be deleted from disk prior to creating as a tar-based phar", s(fname)));
            }
            p.is_tar = true;
            if p.is_brandnew {
                p.is_zip = false;
            }
            drop(p);
            return Ok(phar);
        }
        self.create_or_parse(fname, alias, is_data)
    }

    /// phar_create_or_parse_filename
    fn create_or_parse(
        &self,
        fname: &[u8],
        alias: Option<&[u8]>,
        is_data: bool,
    ) -> Result<ArchiveRef, Why> {
        if !crate::main::fopen_wrappers::check_queued(fname, true) {
            return Err(Why::new());
        }
        // MAXPATHLEN
        if fname.len() >= 1024 {
            return Err(Why::new());
        }
        let actual = expand_filepath(fname);
        if let Some(fp) = Stream::open(&actual) {
            let phar = self.open_from_fp(fp, &actual, alias)?;
            let readonly = self.readonly();
            let mut p = phar.borrow_mut();
            if p.is_data || !readonly {
                p.is_writeable = true;
            }
            drop(p);
            return Ok(phar);
        }
        if self.readonly() && !is_data {
            return Err(format!(
                "creating archive \"{}\" disabled by the php.ini setting phar.readonly",
                s(fname)
            ));
        }
        if actual.len() >= 1024 {
            return Err(Why::new());
        }
        let mut phar = Archive {
            fname: actual,
            version: "1.1.1".to_string(),
            is_temporary_alias: alias.is_none(),
            is_writeable: true,
            is_brandnew: true,
            ..Archive::default()
        };
        phar.set_ext();
        let fname = phar.fname.clone();
        let alias = if is_data {
            phar.is_data = true;
            // tar, unless PharData says otherwise
            phar.is_tar = true;
            None
        } else {
            let holder = alias.and_then(|a| self.alias_map.borrow().get(a).cloned());
            if let (Some(alias), Some(holder)) = (alias, holder) {
                if !self.free_alias(&holder) {
                    return Err(limited(format!("phar error: phar \"{}\" cannot set alias \"{}\", already in use by another phar archive", s(&fname), s(alias))));
                }
            }
            phar.alias = Some(alias.unwrap_or(&fname).to_vec());
            alias
        };
        let phar = Rc::new(RefCell::new(phar));
        self.fname_map.borrow_mut().add(&fname, phar.clone());
        if let Some(alias) = alias {
            let mut map = self.alias_map.borrow_mut();
            map.insert(alias.to_vec(), phar.clone());
        }
        Ok(phar)
    }

    /// phar_open_from_filename: the archive in the file `fname`, opened if
    /// this is its first use.
    pub(super) fn open_filename(
        &self,
        fname: &[u8],
        alias: Option<&[u8]>,
        report: bool,
    ) -> Result<ArchiveRef, Why> {
        let is_data = !fname.windows(5).any(|w| w == b".phar");
        match self.open_parsed(fname, alias, is_data) {
            Err(why) if why.is_empty() => {}
            done => return done,
        }
        if !crate::main::fopen_wrappers::check_queued(fname, true) {
            return Err(Why::new());
        }
        let actual = expand_filepath(fname);
        let Some(fp) = Stream::open(&actual) else {
            if !fname.is_empty() && virtual_cwd::os_path(&actual).is_dir() {
                // (php opens it, and finds out as it reads)
                plain_wrapper::read_failed(8192, libc::EISDIR);
                return Err(format!(
                    "internal corruption of phar \"{}\" (truncated entry)",
                    s(&actual)
                ));
            }
            return Err(match report {
                true => format!("unable to open phar for reading \"{}\"", s(fname)),
                false => Why::new(),
            });
        };
        self.open_from_fp(fp, &actual, alias)
    }

    /// phar_open_executed_filename: Phar::mapPhar() in the file `fname`;
    /// `halts` tells whether `__COMPILER_HALT_OFFSET__` is defined.
    pub(super) fn open_executed(
        &self,
        fname: &[u8],
        alias: Option<&[u8]>,
        halts: impl FnOnce() -> bool,
        open: impl FnOnce() -> Option<Fp>,
    ) -> Result<(), Why> {
        if self.open_parsed(fname, alias, false).is_ok() {
            return Ok(());
        }
        if !halts() {
            return Err("__HALT_COMPILER(); must be declared in a phar".to_string());
        }
        if !crate::main::fopen_wrappers::check_queued(fname, true) {
            return Err(Why::new());
        }
        let actual = expand_filepath(fname);
        let Some(fp) = Stream::open(&actual).or_else(open) else {
            return Err(format!("unable to open phar for reading \"{}\"", s(fname)));
        };
        self.open_from_fp(fp, &actual, alias).map(|_| ())
    }

    /// phar_open_from_fp
    pub(super) fn open_from_fp(
        &self,
        fp: Fp,
        fname: &[u8],
        alias: Option<&[u8]>,
    ) -> Result<ArchiveRef, Why> {
        const WINDOW: usize = 1024;
        let (fp, compression) = source::unpack(fp, fname)?;
        let head = fp.read_some(0, WINDOW);
        if head.starts_with(b"PK\x03\x04") {
            return self.parse_zip(fp, fname, alias);
        }
        if head.len() >= 512 && tar::is_tar(&head, fname) {
            return self.parse_tar(fp, fname, alias, compression);
        }
        let corrupt = |what: &str| format!("internal corruption of phar \"{}\" ({what})", s(fname));
        let mut at = 0;
        // the window behind the last bytes of the one before
        let mut buf = vec![b' '; HALT.len()];
        let mut window = head;
        loop {
            if window.len() < HALT.len() {
                return Err(corrupt("truncated entry"));
            }
            buf.truncate(HALT.len());
            buf.extend_from_slice(&window);
            if let Some(end) = end_of_stub(&buf) {
                let halt_offset = at + end - HALT.len();
                return self.parse_phar(fp, fname, alias, halt_offset, compression);
            }
            if window.len() < WINDOW {
                return Err(corrupt("__HALT_COMPILER(); not found"));
            }
            at += WINDOW;
            buf.drain(..WINDOW);
            window = fp.read_some(at, WINDOW);
        }
    }

    /// phar_parse_pharfile. Metadata is not looked at.
    fn parse_phar(
        &self,
        fp: Fp,
        fname: &[u8],
        alias: Option<&[u8]>,
        mut halt_offset: usize,
        compression: u32,
    ) -> Result<ArchiveRef, Why> {
        let name = || s(fname);
        let corrupt = |what: &str| format!("internal corruption of phar \"{}\" ({what})", s(fname));
        // check for ?>\n and increment accordingly
        let stub_end = || corrupt("truncated manifest at stub end");
        let after = fp.read_some(halt_offset, 5);
        if after.len() < 3 {
            return Err(stub_end());
        }
        if let [b' ' | b'\n', b'?', b'>', rest @ ..] = &after[..] {
            halt_offset += 3;
            halt_offset += match rest {
                [] => return Err(stub_end()),
                [b'\r', b'\n'] => 2,
                [b'\r', ..] => return Err(stub_end()),
                [b'\n', ..] => 1,
                _ => 0,
            };
        }
        let manifest_len = fp
            .read(halt_offset, 4)
            .and_then(|b| Cursor(&b).u32())
            .ok_or_else(|| corrupt("truncated manifest at manifest length"))?
            as usize;
        if manifest_len > 1_048_576 * 100 {
            return Err(format!(
                "manifest cannot be larger than 100 MB in phar \"{}\"",
                name()
            ));
        }
        // MANIFEST_FIXED_LEN: count, version, flags, and the lengths of the
        // alias and the metadata
        const FIXED: usize = 18;
        let header = || corrupt("truncated manifest header");
        let manifest = Some(manifest_len)
            .filter(|&len| len >= FIXED)
            .and_then(|len| fp.read(halt_offset + 4, len))
            .ok_or_else(header)?;
        let mut m = Cursor(&manifest);
        let count = m.u32().ok_or_else(header)? as usize;
        if count == 0 {
            return Err(format!(
                "in phar \"{}\", manifest claims to have zero entries.  Phars must have at least 1 entry",
                name()
            ));
        }
        // big-endian nibbles; the lowest one is unused
        let version = m.take(2).ok_or_else(header)?;
        let version = u16::from_be_bytes([version[0], version[1]]);
        let nibbles = [version >> 12, (version >> 8) & 0xF, (version >> 4) & 0xF];
        let shown_version = nibbles.map(|n| n.to_string()).join(".");
        if version & API_MASK < API_MIN_READ {
            return Err(format!(
                "phar \"{}\" is API version {shown_version}, and cannot be processed",
                name()
            ));
        }
        let mut flags = m.u32().ok_or_else(header)? & !WHOLE | compression;
        let mut signature = None;
        let mut sig_flags = 0;
        if flags & SIGNED != 0 {
            let (kind, hash) = read_signature(&fp, fname)?;
            signature = Some(sig::hex(&hash));
            sig_flags = kind;
        } else if super::ini_flag(b"phar.require_hash") {
            return Err(format!("phar \"{}\" does not have a signature", name()));
        }
        let alias_len = m.u32().ok_or_else(header)? as usize;
        let stored = m.take(alias_len).ok_or_else(|| corrupt("buffer overrun"))?;
        if manifest_len < FIXED + alias_len {
            return Err(header());
        }
        // an alias that is stored is enforced
        let given = alias.filter(|a| !a.is_empty());
        if let Some(alias) = given.filter(|&a| !stored.is_empty() && a != stored) {
            return Err(format!(
                "cannot load phar \"{}\" with implicit alias \"{}\" under different alias \"{}\"",
                name(),
                s(stored),
                s(alias)
            ));
        }
        if count > (manifest_len - FIXED - alias_len) / (5 * 4 + 1) {
            return Err(corrupt("too many manifest entries for size of manifest"));
        }
        let meta_len = m.u32().ok_or_else(header)? as usize;
        let meta = m
            .take(meta_len)
            .ok_or_else(|| corrupt("trying to read past buffer end"))?;
        let mut phar = Archive {
            fname: fname.to_vec(),
            metadata: Meta::parsed(meta),
            version: shown_version,
            halt_offset,
            ..Archive::default()
        };
        let start = halt_offset + manifest_len + 4;
        let mut offset = start;
        let truncated = || corrupt("truncated manifest entry");
        for _ in 0..count {
            // (the lengths and numbers of an entry)
            if m.0.len() < 28 {
                return Err(truncated());
            }
            let len = m.u32().ok_or_else(truncated)? as usize;
            if len == 0 {
                return Err(format!(
                    "zero-length filename encountered in phar \"{}\"",
                    name()
                ));
            }
            if len > m.0.len() - 24 {
                return Err(truncated());
            }
            let mut filename = m.take(len).ok_or_else(truncated)?;
            let is_dir = version & API_MASK >= API_MIN_DIR && filename.ends_with(b"/");
            phar.add_virtual_dirs(filename);
            let mut num = || m.u32().ok_or_else(truncated);
            let mut e = Entry {
                is_dir,
                uncompressed_filesize: num()?,
                timestamp: num()?,
                compressed_filesize: num()?,
                crc32: num()?,
                flags: num()?,
                offset,
                offset_abs: offset,
                ..Entry::default()
            };
            let meta_len = num()? as usize;
            if offset == start || phar.max_timestamp < e.timestamp {
                phar.max_timestamp = e.timestamp;
            }
            if is_dir {
                filename = &filename[..len - 1];
                e.flags |= 0o777;
            }
            e.filename = filename.to_vec();
            e.metadata = Meta::parsed(m.take(meta_len).ok_or_else(truncated)?);
            offset += e.compressed_filesize as usize;
            if !matches!(e.flags & COMPRESSED, COMPRESSED_GZ | COMPRESSED_BZ2)
                && e.uncompressed_filesize != e.compressed_filesize
            {
                return Err(corrupt(
                    "compressed and uncompressed size does not match for uncompressed entry",
                ));
            }
            flags |= e.flags & COMPRESSED;
            // (what a signature covers is sound)
            e.is_crc_checked = flags & SIGNED != 0;
            e.set_inode(fname);
            let e = Rc::new(RefCell::new(e));
            phar.manifest.add(filename, e);
        }
        phar.flags = flags;
        phar.set_ext();
        let own = Some(stored).filter(|a| !a.is_empty()).or(given);
        phar.alias = Some(own.unwrap_or(fname).to_vec());
        phar.sig_flags = sig_flags;
        phar.signature = signature;
        phar.fp = Some(fp);
        phar.is_temporary_alias = stored.is_empty();
        if let Some(alias) = own {
            if !alias_ok(alias) {
                return Err(format!("Cannot open archive \"{}\", invalid alias", name()));
            }
            let holder = self.alias_map.borrow().get(alias).cloned();
            if holder.is_some_and(|h| !self.free_alias(&h)) {
                return Err(format!(
                    "Cannot open archive \"{}\", alias is already in use by existing archive",
                    name()
                ));
            }
        }
        Ok(self.register(phar, own))
    }

    /// Puts an archive that was read into the maps.
    pub(super) fn register(&self, phar: Archive, alias: Option<&[u8]>) -> ArchiveRef {
        let fname = phar.fname.clone();
        let phar = Rc::new(RefCell::new(phar));
        if let Some(alias) = alias {
            let mut map = self.alias_map.borrow_mut();
            map.entry(alias.to_vec()).or_insert_with(|| phar.clone());
        }
        self.fname_map.borrow_mut().add(&fname, phar.clone());
        phar
    }

    /// phar_flush: false where php gives up and says nothing.
    pub(super) fn flush(&self, phar: &ArchiveRef) -> Result<bool, Why> {
        self.flush_ex(phar, None, false)
    }

    /// phar_flush_ex: writes the archive, with the stub `user_stub` or
    /// (`is_default_stub`) the default one.
    pub(super) fn flush_ex(
        &self,
        phar: &ArchiveRef,
        user_stub: Option<&[u8]>,
        is_default_stub: bool,
    ) -> Result<bool, Why> {
        let (is_zip, is_tar) = {
            let mut p = phar.borrow_mut();
            if p.manifest.is_empty() && user_stub.is_none() {
                return Ok(false);
            }
            p.virtual_dirs.clear();
            (p.is_zip, p.is_tar)
        };
        if is_zip {
            return self.flush_zip(phar, user_stub, is_default_stub);
        }
        if is_tar {
            return self.flush_tar(phar, user_stub, is_default_stub);
        }
        if self.readonly() {
            return Ok(false);
        }
        let fname = phar.borrow().fname.clone();
        let oldfile = old_file(&phar.borrow());
        let newfile = Stream::temp();
        let no_temp = |_| "unable to create temporary file".to_string();

        let halt_offset = match user_stub {
            Some(stub) => {
                let len = end_of_stub(stub).ok_or_else(|| {
                    format!(
                        "illegal stub for phar \"{}\" (__HALT_COMPILER(); is missing)",
                        s(&fname)
                    )
                })?;
                newfile.append(&stub[..len]).map_err(no_temp)?;
                newfile.append(b" ?>\r\n").map_err(no_temp)?;
                len + 5
            }
            None => {
                let (halt_offset, is_brandnew) = {
                    let p = phar.borrow();
                    (p.halt_offset, p.is_brandnew)
                };
                match oldfile
                    .as_ref()
                    .filter(|_| halt_offset != 0 && !is_brandnew)
                {
                    Some(old) => {
                        if old.copy(0, halt_offset, &newfile).ok() != Some(halt_offset) {
                            return Err(format!(
                                "unable to copy stub of old phar to new phar \"{}\"",
                                s(&fname)
                            ));
                        }
                        halt_offset
                    }
                    None => {
                        let stub = super::default_stub(b"index.php", b"index.php");
                        newfile.append(&stub).map_err(no_temp)?;
                        stub.len()
                    }
                }
            }
        };
        phar.borrow_mut().halt_offset = halt_offset;
        // (what is in use is only marked)
        clean_deleted(&mut phar.borrow_mut());

        let entries = phar.borrow().entries();
        // where the compressed contents of an entry are
        let mut packed: Vec<Option<(usize, usize)>> = vec![None; entries.len()];
        let shared = Stream::temp();
        let mut global_flags = 0;
        let mut has_dirs = false;
        let mut count = 0u32;
        for (e, packed) in entries.iter().zip(&mut packed) {
            if e.borrow().is_deleted || e.borrow().is_mounted {
                continue;
            }
            count += 1;
            phar.borrow_mut().add_virtual_dirs(&e.borrow().filename);
            has_dirs |= e.borrow().is_dir;
            if (oldfile.is_some() && !e.borrow().is_modified) || e.borrow().is_dir {
                let mut e = e.borrow_mut();
                if e.fp_type == FpType::Ufp {
                    // (the compressed data is copied)
                    e.fp_type = FpType::Fp;
                }
                continue;
            }
            if self.get_efp(phar, e, false).is_none() && self.open_jit(phar, e).is_err() {
                // (php ignores the file and the error)
                continue;
            }
            let no_seek = || {
                format!(
                    "unable to seek to start of file \"{}\" while creating new phar \"{}\"",
                    s(&e.borrow().filename),
                    s(&fname)
                )
            };
            let from = self.seek_efp(phar, e, true).ok_or_else(no_seek)?;
            let file = self.get_efp(phar, e, false).ok_or_else(no_seek)?;
            let mut e = e.borrow_mut();
            let size = e.uncompressed_filesize as usize;
            e.crc32 = file.crc32(from, size);
            e.is_crc_checked = true;
            let comp = e.flags & COMPRESSED;
            if comp == 0 {
                e.compressed_filesize = e.uncompressed_filesize;
                continue;
            }
            let from = e.offset;
            let at = shared.len();
            source::pack(&file, from, size, comp & COMPRESSED_GZ, false, &shared).map_err(
                |_| {
                    format!(
                        "unable to copy compressed file contents of file \"{}\" while creating new phar \"{}\"",
                        s(&e.filename),
                        s(&fname)
                    )
                },
            )?;
            let len = shared.len() - at;
            *packed = Some((at, len));
            e.compressed_filesize = len as u32;
            e.old_flags = e.flags;
            e.is_modified = true;
            global_flags |= comp;
        }
        global_flags |= SIGNED;

        let put = |out: &mut Vec<u8>, n: usize| out.extend((n as u32).to_le_bytes());
        // the manifest behind its length
        let mut manifest = Vec::new();
        {
            let p = phar.borrow();
            put(&mut manifest, count as usize);
            let api = if has_dirs { API } else { API_NODIR };
            manifest.extend(api.to_be_bytes());
            put(&mut manifest, global_flags as usize);
            let alias = match p.is_temporary_alias {
                true => b"",
                false => p.own_alias(),
            };
            put(&mut manifest, alias.len());
            manifest.extend_from_slice(alias);
            put(&mut manifest, p.metadata.bytes().len());
            manifest.extend_from_slice(p.metadata.bytes());
        }
        for e in &entries {
            let e = e.borrow();
            if e.is_deleted || e.is_mounted {
                continue;
            }
            put(&mut manifest, e.filename.len() + usize::from(e.is_dir));
            manifest.extend_from_slice(&e.filename);
            if e.is_dir {
                manifest.push(b'/');
            }
            for n in [
                e.uncompressed_filesize,
                now(),
                e.compressed_filesize,
                e.crc32,
                e.flags,
            ] {
                put(&mut manifest, n as usize);
            }
            put(&mut manifest, e.metadata.bytes().len());
            manifest.extend_from_slice(e.metadata.bytes());
        }
        // (bug #65028: a length that begins as a newline would be taken for
        // the stub's; the byte is what php's buffer has then)
        let meta_len = phar.borrow().metadata.bytes().len();
        if matches!(manifest.len() as u8, b'\r' | b'\n') {
            manifest.push(meta_len as u8);
        }
        let unwritten = |_| {
            format!(
                "unable to write manifest header of new phar \"{}\"",
                s(&fname)
            )
        };
        let len = (manifest.len() as u32).to_le_bytes();
        newfile.append(&len).map_err(unwritten)?;
        newfile.append(&manifest).map_err(unwritten)?;
        drop(manifest);

        // the contents
        let mut offset = newfile.len();
        for (e, packed) in entries.iter().zip(&packed) {
            if e.borrow().is_deleted || e.borrow().is_dir || e.borrow().is_mounted {
                continue;
            }
            let (file, from) = match packed {
                Some((at, _)) => (shared.clone(), *at),
                None => {
                    let from = self.seek_efp(phar, e, false);
                    let file = self.get_efp(phar, e, false);
                    file.zip(from).ok_or_else(|| {
                        format!(
                            "unable to seek to start of file \"{}\" while creating new phar \"{}\"",
                            s(&e.borrow().filename),
                            s(&fname)
                        )
                    })?
                }
            };
            let mut e = e.borrow_mut();
            let size = e.compressed_filesize as usize;
            e.offset = offset;
            e.offset_abs = offset;
            offset += size;
            file.copy(from, size, &newfile).map_err(|_| {
                format!(
                    "unable to write contents of file \"{}\" to new phar \"{}\"",
                    s(&e.filename),
                    s(&fname)
                )
            })?;
            e.is_modified = false;
            if e.fp_type == FpType::Mod {
                e.fp = None;
            }
            if matches!(e.fp_type, FpType::Mod | FpType::Ufp) {
                e.fp_type = FpType::Fp;
            }
        }

        let mut p = phar.borrow_mut();
        let signature = self
            .create_signature(&mut p, &newfile)
            .map_err(|why| format!("phar error: unable to write signature: {why}"))?;
        let mut end = signature;
        if matches!(p.sig_flags, 0x0010..=0x0012) {
            end.extend((end.len() as u32).to_le_bytes());
        }
        end.extend(p.sig_flags.to_le_bytes());
        end.extend(b"GBMB");
        newfile.append(&end).map_err(no_temp)?;

        self.finish_flush(&mut p, newfile)?;
        Ok(true)
    }

    /// The end of the three flushes: `newfile` is what is open of the
    /// archive now, and what its file has, unless it is buffered.
    pub(super) fn finish_flush(&self, p: &mut Archive, newfile: Fp) -> Result<(), Why> {
        p.ufp = None;
        p.is_brandnew = false;
        if p.donotflush {
            p.fp = Some(newfile);
            return Ok(());
        }
        // (a zip archive is not compressed as a whole)
        let flags = if p.is_zip { 0 } else { p.flags };
        let done = write_file(newfile.clone(), &p.fname, flags);
        p.is_unwritten = matches!(done, Err(Unwritten::Full));
        let why = match done {
            Ok(fp) => {
                p.fp = Some(fp);
                return Ok(());
            }
            Err(Unwritten::Unopened) => {
                format!("unable to open new phar \"{}\" for writing", s(&p.fname))
            }
            Err(Unwritten::Full) => {
                format!("unable to write contents of new phar \"{}\"", s(&p.fname))
            }
        };
        p.fp = Some(newfile);
        Err(limited(why))
    }
}

/// What a flush reads what did not change from.
pub(super) fn old_file(phar: &Archive) -> Option<Fp> {
    match &phar.fp {
        Some(fp) if !phar.is_brandnew => Some(fp.clone()),
        _ => Stream::open(&phar.fname),
    }
}

/// phar_flush_clean_deleted_apply
fn clean_deleted(phar: &mut Archive) {
    let gone = phar.manifest.iter().filter(|(_, e)| {
        let e = e.borrow();
        e.is_deleted && e.can_remove()
    });
    let gone: Vec<Rc<[u8]>> = gone.map(|(name, _)| name.clone()).collect();
    for name in gone {
        phar.manifest.remove(&name);
    }
}

/// phar_validate_alias
pub(super) fn alias_ok(alias: &[u8]) -> bool {
    !alias
        .iter()
        .any(|c| matches!(c, b'/' | b'\\' | b':' | b';' | b'\n' | b'\r'))
}

/// The signature at the end of a phar, `[hash][type][GBMB]`, or for an
/// openssl one `[signature][its length][type][GBMB]`: its type, and what it
/// is once it is checked.
fn read_signature(fp: &Stream, fname: &[u8]) -> Result<(u32, Vec<u8>), Why> {
    let name = || s(fname);
    let broken = || format!("phar \"{}\" has a broken signature", name());
    let n = fp.len();
    let end = Some(n)
        .filter(|&n| n >= 28)
        .and_then(|n| fp.read(n - 8, 8))
        .filter(|end| end.ends_with(b"GBMB"))
        .ok_or_else(broken)?;
    let kind = Cursor(&end).u32().ok_or_else(broken)?;
    let (len, algo) = match kind {
        0x0004 => (64, "SHA512"),
        0x0003 => (32, "SHA256"),
        0x0002 => (20, "SHA1"),
        0x0001 => (16, "MD5"),
        0x0010..=0x0012 => {
            let len = fp.read(n - 12, 4).and_then(|b| Cursor(&b).u32());
            let len = len.ok_or_else(|| {
                format!(
                    "phar \"{}\" openssl signature length could not be read",
                    name()
                )
            })? as usize;
            let start = (n - 12).checked_sub(len).filter(|&start| start != 0);
            let (start, found) = start
                .and_then(|start| Some((start, fp.read(start, len)?)))
                .ok_or_else(|| {
                    format!("phar \"{}\" openssl signature could not be read", name())
                })?;
            let hash = sig::check_signature(fp, start, kind, &found, fname).map_err(|why| {
                format!(
                    "phar \"{}\" openssl signature could not be verified: {why}",
                    name()
                )
            })?;
            return Ok((kind, hash));
        }
        _ => {
            return Err(format!(
                "phar \"{}\" has a broken or unsupported signature",
                name()
            ))
        }
    };
    let start = n.checked_sub(len + 8).ok_or_else(broken)?;
    let stored = fp.read(start, len).ok_or_else(broken)?;
    let hash = sig::check_signature(fp, start, kind, &stored, fname).map_err(|why| {
        format!(
            "phar \"{}\" {algo} signature could not be verified: {why}",
            name()
        )
    })?;
    Ok((kind, hash))
}
