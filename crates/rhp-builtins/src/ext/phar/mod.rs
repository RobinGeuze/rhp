//! The `phar` extension — enough of it to read and execute a native phar
//! (notably `composer.phar`): a native-format parser, SHA-256/512 signature
//! verification, a read-only `phar://` stream wrapper, and `Phar::mapPhar()`.
//!
//! Format (verified against composer.phar): `[stub] [manifest] [file data]
//! [signature]`, little-endian except the 2-byte API version. The stub is PHP
//! ending in `__HALT_COMPILER();`; the manifest begins just after. See
//! `docs/design/history/modules-and-streams.md` §3 for the exact field layout.
//!
//! Scope: READ-ONLY. Compressed entries use raw DEFLATE (via `flate2`) or bzip2
//! (via the `bzip2` crate over C libbz2). Tar archives are read by `phar://` and
//! by `PharData` (`tar.rs`), which also writes them, and so are zip archives
//! (`zip.rs`). Writing executable phars and writing through `phar://` are
//! deferred.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use flate2::read::DeflateDecoder;
use md5::Md5;
use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

mod source;
mod tar;
mod zip;

use source::{open_entry, unpack, Check, Contents, Source};

use crate::main::streams::ops::{OpsStream, StreamOps};
use crate::main::streams::stream_errors::{self, Code, StreamError, OF_STREAM};
use crate::main::streams::{StatInfo, StreamWrapper, WrapperReg};
use crate::{Host, Thrown};

// --- little-endian readers ---------------------------------------------------

fn u32le(b: &[u8], pos: usize) -> Option<u32> {
    b.get(pos..pos + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

// --- parsed archive ----------------------------------------------------------

#[derive(Clone)]
struct Entry {
    offset: usize, // absolute offset of the data block in the archive
    csize: usize,
    usize_: usize,
    flags: u32,
    timestamp: u32,
    crc32: u32,
    meta: Vec<u8>,
    /// In a zip archive, where its local header is.
    header: Option<usize>,
}

impl Entry {
    /// How much php reads of an entry that is not compressed: its size, which
    /// a zip archive may give wrong. (A link in a tar archive has a size of
    /// its own.)
    fn stored(&self) -> usize {
        match self.header {
            Some(_) => self.usize_,
            None => self.csize,
        }
    }
}

/// A parsed, read-only native phar.
pub struct PharArchive {
    src: Rc<Source>,
    alias: Vec<u8>,
    /// Filesystem path the archive was loaded from (for canonical `phar://` URLs).
    path: Vec<u8>,
    entries: HashMap<Vec<u8>, Entry>,
    /// The directories the manifest names: their flags and time.
    dirs: HashMap<Vec<u8>, (u32, u32)>,
    /// The metadata of the directories that have some.
    dir_meta: HashMap<Vec<u8>, Vec<u8>>,
    /// The entries and directories in the manifest's order.
    names: Vec<Vec<u8>>,
    /// Entries that were deleted while there is an object of them, which
    /// php's directories still show.
    ghosts: Vec<Vec<u8>>,
    /// Manifest entries, directories included.
    count: usize,
    /// The API version nibbles, as in `1.1.1`.
    version: u16,
    /// The signature type and the signature itself.
    signature: Option<(u32, Vec<u8>)>,
    /// The compression of the whole file: a `COMPRESSED_*` flag or 0.
    compression: u32,
    /// The archive's metadata, still serialized.
    meta: Vec<u8>,
    /// The end of the stub.
    halt_offset: usize,
    /// For a tar or zip archive: whether it is an executable one.
    tar: Option<bool>,
    /// A zip archive.
    zip: bool,
}

const COMPRESSED_GZ: u32 = 0x1000;
const COMPRESSED_BZ2: u32 = 0x2000;
const SIG_PRESENT: u32 = 0x1_0000;
/// PHAR_API_MIN_READ.
const API_MIN_READ: u16 = 0x1000;

impl PharArchive {
    /// A data archive without entries.
    fn empty(src: Rc<Source>, path: &[u8]) -> PharArchive {
        PharArchive {
            src,
            alias: Vec::new(),
            path: path.to_vec(),
            entries: HashMap::new(),
            dirs: HashMap::new(),
            dir_meta: HashMap::new(),
            names: Vec::new(),
            ghosts: Vec::new(),
            count: 0,
            version: 0x1110,
            signature: None,
            compression: 0,
            meta: Vec::new(),
            halt_offset: 0,
            tar: Some(false),
            zip: false,
        }
    }

    /// `Phar::PHAR`, `Phar::TAR` or `Phar::ZIP`.
    fn format(&self) -> i64 {
        match (self.zip, self.tar) {
            (true, _) => 3,
            (_, Some(_)) => 2,
            _ => 1,
        }
    }

    /// Parse a native phar, verifying the signature. Only the manifest is
    /// read into memory.
    fn parse(src: Source, path: &[u8], notice: bool) -> Result<PharArchive, String> {
        let (src, compression) = unpack(src, path, notice)?;
        let head = src.head();
        if head.starts_with(b"PK\x03\x04") {
            let mut zip = zip::read(src, path, true)?;
            zip.compression = compression;
            return Ok(zip);
        }
        if tar::is_tar(&head, path) {
            let tar = tar::read(&src, path)?;
            return Ok(tar.into_archive(Rc::new(src), path, compression));
        }
        // Manifest begins just after `__HALT_COMPILER` + optional `(); ?>` + newline.
        let manifest_start = halt_offset(&src).ok_or_else(|| {
            // phar_open_from_fp reads 1024 bytes at a time and takes a read
            // shorter than the token for a truncated file.
            let what = if src.len() % 1024 < b"__HALT_COMPILER();".len() {
                "truncated entry"
            } else {
                "__HALT_COMPILER(); not found"
            };
            format!(
                "internal corruption of phar \"{}\" ({what})",
                String::from_utf8_lossy(path)
            )
        })?;
        let mut pos = manifest_start;
        // phar_parse_pharfile's header checks, in its order and wording.
        let corrupt = |what: &str| {
            format!(
                "internal corruption of phar \"{}\" ({what})",
                String::from_utf8_lossy(path)
            )
        };
        if ends_in_stub(&src) {
            return Err(corrupt("truncated manifest at stub end"));
        }
        let manifest_len = src
            .read_at(pos, 4)
            .and_then(|b| u32le(&b, 0))
            .ok_or_else(|| corrupt("truncated manifest at manifest length"))?
            as usize;
        if manifest_len > 1048576 * 100 {
            return Err(format!(
                "manifest cannot be larger than 100 MB in phar \"{}\"",
                String::from_utf8_lossy(path)
            ));
        }
        pos += 4;
        // MANIFEST_FIXED_LEN: count, API version, flags, alias length, metadata length.
        if manifest_len < 18 || src.len() < pos + manifest_len {
            return Err(corrupt("truncated manifest header"));
        }
        // File data begins after the manifest; `pos` indexes the
        // manifest's own bytes from here on.
        let data_start = pos + manifest_len;
        let manifest = src
            .read_at(pos, manifest_len)
            .ok_or_else(|| corrupt("truncated manifest header"))?;
        let data: &[u8] = &manifest;
        let mut pos = 0;
        let num_files = u32le(data, pos).ok_or("truncated file count")? as usize;
        if num_files == 0 {
            return Err(format!(
                "in phar \"{}\", manifest claims to have zero entries.  Phars must have at least 1 entry",
                String::from_utf8_lossy(path)
            ));
        }
        pos += 4;
        // API version, big-endian nibbles; the lowest one is unused
        let version = data
            .get(pos..pos + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .ok_or("truncated API version")?;
        if version & 0xFFF0 < API_MIN_READ {
            return Err(format!(
                "phar \"{}\" is API version {}.{}.{}, and cannot be processed",
                String::from_utf8_lossy(path),
                version >> 12,
                (version >> 8) & 0xF,
                (version >> 4) & 0xF
            ));
        }
        pos += 2;
        let global_flags = u32le(data, pos).ok_or("truncated global flags")?;
        pos += 4;
        let signature = if global_flags & SIG_PRESENT != 0 {
            Some(verify_signature(&src, path)?)
        } else if require_hash() {
            return Err(format!(
                "phar \"{}\" does not have a signature",
                String::from_utf8_lossy(path)
            ));
        } else {
            None
        };
        let alias_len = u32le(data, pos).ok_or("truncated alias length")? as usize;
        pos += 4;
        let alias = data
            .get(pos..pos + alias_len)
            .ok_or_else(|| corrupt("buffer overrun"))?
            .to_vec();
        pos += alias_len;
        if manifest_len < 18 + alias_len {
            return Err(corrupt("truncated manifest header"));
        }
        if num_files > (manifest_len - 18 - alias_len) / (5 * 4 + 1) {
            return Err(corrupt("too many manifest entries for size of manifest"));
        }
        let meta_len = u32le(data, pos).ok_or("truncated global metadata length")? as usize;
        pos += 4;
        let meta = data
            .get(pos..pos + meta_len)
            .ok_or_else(|| corrupt("trying to read past buffer end"))?
            .to_vec();
        pos += meta_len;

        let mut entries = HashMap::with_capacity(num_files);
        let mut dirs = HashMap::new();
        let mut dir_meta = HashMap::new();
        let mut names = Vec::with_capacity(num_files);
        let mut cursor = data_start;
        for _ in 0..num_files {
            let entry = || corrupt("truncated manifest entry");
            let num = |at: usize| u32le(data, at).ok_or_else(entry);
            // (the lengths and numbers of an entry: 28 bytes)
            if data.len() < pos + 28 {
                return Err(entry());
            }
            let name_len = num(pos)? as usize;
            pos += 4;
            if name_len == 0 {
                return Err(format!(
                    "zero-length filename encountered in phar \"{}\"",
                    String::from_utf8_lossy(path)
                ));
            }
            if name_len > data.len() - pos - 24 {
                return Err(entry());
            }
            let name = data[pos..pos + name_len].to_vec();
            pos += name_len;
            let usize_ = num(pos)? as usize;
            let timestamp = num(pos + 4)?;
            let csize = num(pos + 8)? as usize;
            let crc32 = num(pos + 12)?;
            let flags = num(pos + 16)?;
            let em_len = num(pos + 20)? as usize;
            pos += 24;
            let meta = data.get(pos..pos + em_len).ok_or_else(entry)?.to_vec();
            pos += em_len;
            if flags & (COMPRESSED_GZ | COMPRESSED_BZ2) == 0 && usize_ != csize {
                return Err(corrupt(
                    "compressed and uncompressed size does not match for uncompressed entry",
                ));
            }

            // Directories (trailing '/') carry no data block.
            if let Some(dir) = name.strip_suffix(b"/") {
                dirs.insert(dir.to_vec(), (flags, timestamp));
                names.push(dir.to_vec());
                if !meta.is_empty() {
                    dir_meta.insert(dir.to_vec(), meta);
                }
            } else {
                names.push(name.clone());
                entries.insert(
                    name,
                    Entry {
                        offset: cursor,
                        csize,
                        usize_,
                        flags,
                        timestamp,
                        crc32,
                        meta,
                        header: None,
                    },
                );
                cursor += csize;
            }
        }

        drop(manifest);
        Ok(PharArchive {
            src: Rc::new(src),
            alias,
            path: path.to_vec(),
            entries,
            dirs,
            dir_meta,
            names,
            ghosts: Vec::new(),
            count: num_files,
            version,
            signature,
            compression,
            meta,
            halt_offset: manifest_start,
            tar: None,
            zip: false,
        })
    }

    /// The contents of an entry, as `phar://` reads it.
    fn read(&self, entry: &[u8]) -> Option<Vec<u8>> {
        self.open(entry, true).ok()
    }

    /// phar_open_entry_fp: the contents of the entry `name`, or what is
    /// wrong with it (nothing if it is not there). An entry that is not
    /// compressed has its crc32 checked only by `phar://` (`verify`).
    fn open(&self, name: &[u8], verify: bool) -> Result<Vec<u8>, String> {
        self.contents(name, verify, false).map(|c| c.read())
    }

    /// [`PharArchive::open`], with the `notice` of a filter that fails.
    fn contents(&self, name: &[u8], verify: bool, notice: bool) -> Result<Contents, String> {
        let e = self.entries.get(name).ok_or_else(String::new)?;
        let check = Check {
            // (what a phar's signature covers is sound)
            crc: verify && (self.zip || self.signature.is_none()),
            summed: self.tar.is_none() || self.zip,
            notice,
        };
        open_entry(&self.src, &self.path, name, e, check)
    }

    /// The bytes of an entry, decompressed as far as they are sound.
    fn unpacked(&self, e: &Entry) -> Option<Vec<u8>> {
        use std::io::Read;
        let raw = self.src.read_at(e.offset, e.csize)?;
        let mut out = Vec::new();
        if e.flags & COMPRESSED_GZ != 0 {
            let _ = DeflateDecoder::new(&raw[..]).read_to_end(&mut out);
        } else if e.flags & COMPRESSED_BZ2 != 0 {
            let _ = bzip2::read::BzDecoder::new(&raw[..]).read_to_end(&mut out);
        } else {
            return Some(raw.into_owned());
        }
        Some(out)
    }

    /// php's `phar_set_inode`: the low 16 bits of zend's DJB string hash of
    /// archive path + entry name (capped at MAXPATHLEN bytes).
    fn entry_inode(&self, entry: &[u8]) -> i64 {
        let mut tmp = [&self.path[..], entry].concat();
        tmp.truncate(1024);
        let mut h: u64 = 5381;
        for &b in &tmp {
            // zend hashes `char`, which is signed on x86-64 (unsigned on arm64).
            let v = if cfg!(target_arch = "x86_64") {
                b as i8 as i64 as u64
            } else {
                b as u64
            };
            h = h.wrapping_mul(33).wrapping_add(v);
        }
        (h & 0xffff) as i64
    }

    /// php `phar_dostat` for a file entry (the write bits are masked off
    /// unless the archive is a `writable` one).
    #[allow(clippy::unnecessary_cast)]
    fn entry_stat(&self, entry: &[u8], writable: bool) -> Option<StatInfo> {
        self.entries.get(entry).map(|e| {
            let perms = e.flags & if writable { 0o777 } else { 0o555 };
            let mode = perms | libc::S_IFREG as u32;
            StatInfo {
                is_regular: true,
                size: e.usize_ as u64,
                mode,
                mtime: e.timestamp as i64,
                atime: e.timestamp as i64,
                ctime: e.timestamp as i64,
                nlink: 1,
                rdev: -1,
                dev: 0xc,
                ino: self.entry_inode(entry),
                blksize: -1,
                blocks: -1,
                ..StatInfo::default()
            }
        })
    }

    /// php `phar_dostat` for the directory `dir`, which may have a manifest
    /// entry of its own.
    #[allow(clippy::unnecessary_cast)]
    fn dir_stat(&self, dir: &[u8], writable: bool) -> StatInfo {
        let own = self.dirs.get(dir);
        let (perms, time) = own.copied().unwrap_or_else(|| {
            let files = self.entries.values().map(|e| e.timestamp);
            let dirs = self.dirs.values().map(|d| d.1);
            // (php's max_timestamp, which only a native archive has)
            let native = self.format() == 1;
            let last = files.chain(dirs).max().filter(|_| native);
            (0o777, last.unwrap_or(0))
        });
        let time = i64::from(time);
        StatInfo {
            is_dir: true,
            mode: (perms & if writable { 0o777 } else { 0o555 }) | libc::S_IFDIR as u32,
            ino: own.map_or(0, |_| self.entry_inode(dir)),
            mtime: time,
            atime: time,
            ctime: time,
            nlink: 1,
            rdev: -1,
            dev: 0xc,
            blksize: -1,
            blocks: -1,
            ..StatInfo::default()
        }
    }

    /// Immediate children of directory `prefix`, sorted (php sorts phar dir
    /// streams by binary name compare).
    fn list_dir(&self, prefix: &[u8]) -> Option<Vec<Vec<u8>>> {
        if !prefix.is_empty() && !self.has_dir(prefix) {
            return None;
        }
        if is_magic(prefix) {
            return Some(Vec::new());
        }
        let mut p = prefix.to_vec();
        if !p.is_empty() {
            p.push(b'/');
        }
        let mut names: Vec<Vec<u8>> = Vec::new();
        let own = self.entries.keys().chain(self.dirs.keys());
        for k in own.chain(&self.ghosts) {
            if prefix.is_empty() && is_magic(k) {
                continue;
            }
            if let Some(rest) = k.strip_prefix(&p[..]) {
                let child = match rest.iter().position(|&b| b == b'/' || b == 0) {
                    Some(i) => &rest[..i],
                    None => rest,
                };
                if !child.is_empty() {
                    names.push(child.to_vec());
                }
            }
        }
        names.sort();
        names.dedup();
        Some(names)
    }

    fn has_dir(&self, prefix: &[u8]) -> bool {
        let mut p = prefix.to_vec();
        if !p.is_empty() && !p.ends_with(b"/") {
            p.push(b'/');
        }
        self.dirs.contains_key(prefix)
            || self
                .entries
                .keys()
                .chain(self.dirs.keys())
                .any(|k| k.starts_with(&p))
    }
}

/// Whether an executable archive has to be signed.
fn require_hash() -> bool {
    crate::ini_value(b"phar.require_hash")
        .flatten()
        .is_some_and(|v| crate::ini_parse_bool(&v))
}

/// Whether the file ends where its stub does: fewer than three bytes after
/// the token, or nothing after the ` ?>` there.
fn ends_in_stub(src: &Source) -> bool {
    let Some(after) = src.find(HALT).map(|at| at + HALT.len()) else {
        return false;
    };
    match src.read_at(after, 3).as_deref() {
        None => true,
        Some([b' ' | b'\n', b'?', b'>']) => match src.read_at(after + 3, 1).as_deref() {
            None => true,
            Some(b"\r") => src.len() == after + 4,
            Some(_) => false,
        },
        Some(_) => false,
    }
}

/// The token before the manifest, in any case.
const HALT: &[u8] = b"__HALT_COMPILER();";

/// Offset of the manifest: just after the token and, if they follow, ` ?>`
/// and a newline.
fn halt_offset(src: &Source) -> Option<usize> {
    let at = src.find(HALT)? + HALT.len();
    let data = src.read_at(at, (src.len() - at).min(5))?;
    Some(
        at + match &data[..] {
            [b' ' | b'\n', b'?', b'>', b'\r', b'\n'] => 5,
            [b' ' | b'\n', b'?', b'>', b'\n', ..] => 4,
            [b' ' | b'\n', b'?', b'>', ..] => 3,
            _ => 0,
        },
    )
}

/// Verify the trailing signature `[hash][type(4,LE)][GBMB]` over
/// `data[0 .. len-(hashlen+8)]`. Supports MD5, SHA-1, SHA-256 and SHA-512
/// (composer uses SHA-512), all verified byte-for-byte. OpenSSL signatures
/// (types 0x10/0x11/0x12: `[sig][siglen(4,LE)][type][GBMB]`, RSA over SHA-1 /
/// SHA-256 / SHA-512) are verified against `<phar path>.pubkey`, as php does.
fn verify_signature(src: &Source, path: &[u8]) -> Result<(u32, Vec<u8>), String> {
    let broken = || {
        format!(
            "phar \"{}\" has a broken signature",
            String::from_utf8_lossy(path)
        )
    };
    let n = src.len();
    if n < 28 || src.read_at(n - 4, 4).as_deref() != Some(b"GBMB") {
        return Err(broken());
    }
    let sig_type = src
        .read_at(n - 8, 4)
        .and_then(|b| u32le(&b, 0))
        .ok_or_else(broken)?;
    let (hashlen, algo) = match sig_type {
        0x0004 => (64, "SHA512"),
        0x0003 => (32, "SHA256"),
        0x0002 => (20, "SHA1"),
        0x0001 => (16, "MD5"),
        0x0010..=0x0012 => return verify_openssl_signature(src, sig_type, path),
        _ => {
            return Err(format!(
                "phar \"{}\" has a broken or unsupported signature",
                String::from_utf8_lossy(path)
            ))
        }
    };
    let body_len = n.checked_sub(hashlen + 8).ok_or_else(broken)?;
    let stored = src.read_at(body_len, hashlen).ok_or_else(broken)?;
    let digest = check_signature(src, body_len, sig_type, &stored, path).map_err(|why| {
        format!(
            "phar \"{}\" {algo} signature could not be verified: {why}",
            String::from_utf8_lossy(path)
        )
    })?;
    Ok((sig_type, digest))
}

/// php's `phar_verify_signature`: whether `sig` signs the first `end` bytes
/// of `src`. Returns the signature, or php's reason.
fn check_signature(
    src: &Source,
    end: usize,
    sig_type: u32,
    sig: &[u8],
    path: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let pubkey = [path, b".pubkey"].concat();
    let pubkey = crate::zend::virtual_cwd::os_path(&pubkey);
    if let 0x0010..=0x0012 = sig_type {
        let pem = match std::fs::read(pubkey) {
            Ok(p) if !p.is_empty() => p,
            _ => return Err("openssl public key could not be read"),
        };
        let algo = match sig_type {
            0x0012 => "sha512",
            0x0011 => "sha256",
            _ => "sha1",
        };
        let body = src.read_at(0, end).ok_or("broken openssl signature")?;
        return match crate::ext::openssl::verify_with_pem(&pem, algo, &body, sig) {
            Some(true) => Ok(sig.to_vec()),
            Some(false) => Err("broken openssl signature"),
            None => Err("openssl signature could not be processed"),
        };
    }
    // A key says the archive is signed with openssl: a keyless hash instead is
    // a downgrade.
    if std::fs::metadata(pubkey).is_ok() {
        return Err("openssl public key found, but the signature does not use openssl");
    }
    let digest = hash_prefix(src, end, sig_type).ok_or("broken or unsupported signature")?;
    match sig.get(..digest.len()) {
        Some(s) if s == digest => Ok(digest),
        // (php's SHA512 arm has the openssl one's text, and so has a SHA256
        // signature that is too short)
        None if sig_type == 0x0003 => Err("broken openssl signature"),
        _ if sig_type == 0x0004 => Err("broken openssl signature"),
        _ => Err("broken signature"),
    }
}

/// The keyless signature of type `sig_type` over the first `len` bytes.
fn hash_prefix(src: &Source, len: usize, sig_type: u32) -> Option<Vec<u8>> {
    match sig_type {
        0x0004 => digest_prefix::<Sha512>(src, len),
        0x0003 => digest_prefix::<Sha256>(src, len),
        0x0002 => digest_prefix::<Sha1>(src, len),
        0x0001 => digest_prefix::<Md5>(src, len),
        _ => None,
    }
}

/// The `D` digest of the first `len` bytes of `src`.
fn digest_prefix<D: Digest>(src: &Source, len: usize) -> Option<Vec<u8>> {
    let mut d = D::new();
    src.for_each_chunk(len, |c| d.update(c))?;
    Some(d.finalize().to_vec())
}

/// The OpenSSL signature arms of [`verify_signature`] (php-src
/// `phar_verify_signature`): RSA verify of everything before the signature
/// with the PEM public key in `<path>.pubkey`.
fn verify_openssl_signature(
    src: &Source,
    sig_type: u32,
    path: &[u8],
) -> Result<(u32, Vec<u8>), String> {
    let n = src.len();
    let fname = String::from_utf8_lossy(path).into_owned();
    let len_at = n
        .checked_sub(12)
        .ok_or_else(|| format!("phar \"{fname}\" openssl signature length could not be read"))?;
    let sig_len = src
        .read_at(len_at, 4)
        .and_then(|b| u32le(&b, 0))
        .ok_or_else(|| format!("phar \"{fname}\" openssl signature length could not be read"))?
        as usize;
    let sig_start = len_at
        .checked_sub(sig_len)
        .ok_or_else(|| format!("phar \"{fname}\" openssl signature could not be read"))?;
    let unreadable = || format!("phar \"{fname}\" openssl signature could not be read");
    let sig = src.read_at(sig_start, sig_len).ok_or_else(unreadable)?;
    match check_signature(src, sig_start, sig_type, &sig, path) {
        Ok(sig) => Ok((sig_type, sig)),
        Err(why) => Err(format!(
            "phar \"{fname}\" openssl signature could not be verified: {why}"
        )),
    }
}

// --- the phar:// wrapper -----------------------------------------------------

/// `phar://` wrapper. Holds the archives opened via `Phar::mapPhar` /
/// `Phar::loadPhar`, keyed by alias and by filesystem path.
pub struct PharWrapper {
    archives: RefCell<HashMap<Vec<u8>, Rc<PharArchive>>>,
    /// Looking up again what open_basedir has already warned about.
    quiet: Cell<bool>,
    /// php's `phar->is_writeable`: the archives a PharData object, or with
    /// `phar.readonly` off a Phar one, was made of.
    writable: RefCell<HashSet<Vec<u8>>>,
    /// The archive itself was asked for as a script, and has no stub.
    no_stub: Cell<bool>,
    /// PHAR_G(cwd): the directory in its archive of the first file that ran
    /// from one, if it is in one.
    cwd: RefCell<Option<Option<Vec<u8>>>>,
    /// How many Phar, PharData and PharFileInfo objects there are of an
    /// archive, by its path (php's `phar->refcount`).
    refs: RefCell<HashMap<Vec<u8>, i64>>,
    /// The sources that entries of the prelude's refer to by number. They
    /// belong to the archives.
    sources: RefCell<HashMap<i64, Weak<Source>>>,
    last_source: Cell<i64>,
    /// The sources of the archives PharData has open, by their path.
    data: RefCell<HashMap<Vec<u8>, Rc<Source>>>,
    /// The archives that were closed as another one took their alias, which
    /// PharData is still to forget.
    closed: RefCell<Vec<Vec<u8>>>,
}

impl PharWrapper {
    fn new() -> PharWrapper {
        PharWrapper {
            archives: RefCell::new(HashMap::new()),
            quiet: Cell::new(false),
            writable: RefCell::new(HashSet::new()),
            no_stub: Cell::new(false),
            cwd: RefCell::new(None),
            refs: RefCell::default(),
            sources: RefCell::default(),
            last_source: Cell::new(0),
            data: RefCell::default(),
            closed: RefCell::default(),
        }
    }

    /// The archive in the file `path` is written to from now on.
    fn note_writable(&self, path: &[u8]) {
        let mut w = self.writable.borrow_mut();
        // (phar:// names an archive by its real path)
        if let Some(real) = crate::zend::virtual_cwd::realpath(path) {
            w.insert(real);
        }
        w.insert(path.to_vec());
    }

    fn is_writable(&self, arc: &PharArchive) -> bool {
        self.writable.borrow().contains(&arc.path)
    }

    /// Whether `arch` names a data archive that is open (phar_get_archive).
    fn is_open_data(&self, arch: &[u8]) -> bool {
        let real = crate::zend::virtual_cwd::expand_filepath(arch);
        if self.writable.borrow().contains(&real) {
            return true;
        }
        let m = self.archives.borrow();
        m.get(arch)
            .or_else(|| m.get(&real))
            .is_some_and(|a| a.tar == Some(false))
    }

    /// The number of an archive's source.
    fn source_id(&self, src: &Rc<Source>) -> i64 {
        let mut all = self.sources.borrow_mut();
        all.retain(|_, s| s.strong_count() != 0);
        let known = all.iter().find(|(_, s)| s.as_ptr() == Rc::as_ptr(src));
        if let Some((id, _)) = known {
            return *id;
        }
        let id = self.last_source.get() + 1;
        self.last_source.set(id);
        all.insert(id, Rc::downgrade(src));
        id
    }

    fn source(&self, id: i64) -> Option<Rc<Source>> {
        self.sources.borrow().get(&id)?.upgrade()
    }

    /// The archive in the file `path` is not open any more.
    fn forget(&self, path: &[u8]) {
        self.archives.borrow_mut().retain(|_, a| a.path != path);
        self.data.borrow_mut().remove(path);
    }

    /// The data archive `arc` is what is open of its file now, under the
    /// aliases there were and the new one `alias`.
    fn replace(&self, arc: PharArchive, alias: Option<&[u8]>) {
        let path = arc.path.clone();
        let arc = Rc::new(arc);
        for a in self.archives.borrow_mut().values_mut() {
            if a.path == path {
                *a = arc.clone();
            }
        }
        self.data.borrow_mut().insert(path.clone(), arc.src.clone());
        self.install(&path, alias, arc);
    }

    /// The alias `arc` has in itself, or else the one `asked` for, is its
    /// from now on, unless an archive that is in use has it (which
    /// phar_free_alias tells; it closes one that is not).
    fn claim_alias(&self, arc: &PharArchive, asked: Option<&[u8]>) -> Result<(), String> {
        let own = Some(&arc.alias[..]).filter(|a| !a.is_empty());
        let Some(alias) = own.or(asked) else {
            return Ok(());
        };
        let holder = self.archives.borrow().get(alias).map(|a| a.path.clone());
        let Some(holder) = holder.filter(|h| *h != arc.path) else {
            return Ok(());
        };
        if !self.refs.borrow().contains_key(&holder) {
            self.forget(&holder);
            self.closed.borrow_mut().push(holder);
            return Ok(());
        }
        let path = String::from_utf8_lossy(&arc.path);
        Err(match arc.format() {
            1 => format!(
                "Cannot open archive \"{path}\", alias is already in use by existing archive"
            ),
            2 => format!(
                "phar error: Unable to add tar-based phar \"{path}\", alias is already in use"
            ),
            _ => {
                let kind = if own.is_some() {
                    "implicit"
                } else {
                    "explicit"
                };
                format!("phar error: Unable to add zip-based phar \"{path}\" with {kind} alias, alias is already in use")
            }
        })
    }

    /// Register a parsed archive under its filesystem path, its manifest alias,
    /// and an explicit alias (from `mapPhar`), so all `phar://` forms resolve.
    fn install(&self, path: &[u8], explicit_alias: Option<&[u8]>, arc: Rc<PharArchive>) {
        let mut m = self.archives.borrow_mut();
        m.insert(path.to_vec(), arc.clone());
        if !arc.alias.is_empty() {
            m.insert(arc.alias.clone(), arc.clone());
        }
        if let Some(a) = explicit_alias {
            if !a.is_empty() {
                m.insert(a.to_vec(), arc.clone());
            }
        }
    }

    fn map_phar(
        &self,
        path: &[u8],
        alias: Option<&[u8]>,
        src: Source,
    ) -> Result<Rc<PharArchive>, String> {
        let arc = PharArchive::parse(src, path, true)?;
        // A stored (implicit) alias is enforced over an explicit one.
        if let Some(a) = alias {
            if !arc.alias.is_empty() && arc.alias != a {
                return Err(format!(
                    "cannot load phar \"{}\" with implicit alias \"{}\" under different alias \"{}\"",
                    String::from_utf8_lossy(path),
                    String::from_utf8_lossy(&arc.alias),
                    String::from_utf8_lossy(a)
                ));
            }
        }
        self.claim_alias(&arc, alias)?;
        let arc = Rc::new(arc);
        self.install(path, alias, arc.clone());
        Ok(arc)
    }

    /// The canonical `phar://<real-path>/<entry>` URL for `url` (php reports the
    /// archive's real path in `__FILE__`, even when accessed via its alias).
    fn canonical_url(&self, url: &[u8]) -> Option<Vec<u8>> {
        let (arc, mut entry) = self.resolve(url)?;
        if arc.entries.contains_key(before_query(&entry)) {
            entry.truncate(before_query(&entry).len());
        }
        let mut out = b"phar://".to_vec();
        out.extend_from_slice(&arc.path);
        if !entry.is_empty() {
            out.push(b'/');
            out.extend_from_slice(&entry);
        }
        Some(out)
    }

    /// Resolve `phar://<archive>/<entry>` to the archive and the normalized
    /// entry path, by longest registered-key prefix match.
    fn resolve(&self, url: &[u8]) -> Option<(Rc<PharArchive>, Vec<u8>)> {
        let rest = after_scheme(url)?;
        if !self.has_archive_for(rest) {
            self.open_from_path(rest);
        }
        let m = self.archives.borrow();
        let mut best: Option<(&Vec<u8>, usize)> = None;
        for key in m.keys() {
            let matches = rest == key.as_slice()
                || (rest.len() > key.len() && rest.starts_with(key) && rest[key.len()] == b'/');
            if matches && best.map(|(_, l)| key.len() > l).unwrap_or(true) {
                best = Some((key, key.len()));
            }
        }
        let (key, klen) = best?;
        let arc = m.get(key)?.clone();
        let entry = fix_filepath(&rest[klen..]);
        Some((arc, entry[1..].to_vec()))
    }
}

impl PharWrapper {
    /// Leaves the reason `url` does not open with `mode` for "Failed to
    /// open stream", when php gives one.
    fn note_refusal(&self, url: &[u8], mode: &[u8]) {
        let again = self.quiet.replace(true);
        let why = self.refusal(url, mode);
        self.quiet.set(again);
        if let Some(why) = why {
            crate::main::streams::note_wrapper_error(rhp_values::text::lossless(&why));
        }
    }

    /// phar_parse_url's error for reading `url`, if there is one; an empty
    /// text where php logs none.
    fn parse_url_error(&self, url: &[u8]) -> Option<(Code, Vec<u8>)> {
        let Some((arch, _)) = split_fname(self, url, 2, 0) else {
            let name = url.get(7..).unwrap_or_default();
            return Some(if has_extension(name) {
                let msg = [
                    b"phar error: invalid url or non-existent phar \"",
                    url,
                    b"\"",
                ];
                (Code::InvalidUrl, msg.concat())
            } else {
                let msg = [
                    b"phar error: no directory in \"",
                    url,
                    b"\", must have at least phar://",
                    name,
                    b"/ for root directory (always use full path to a new phar)",
                ];
                (Code::InvalidPath, msg.concat())
            });
        };
        if self.resolve(url).is_some() {
            return None;
        }
        // phar_open_from_filename: why the archive is not sound
        let actual = crate::zend::virtual_cwd::expand_filepath(&arch);
        let why = Source::open(&arch).and_then(|src| self.unsound(src, &actual));
        Some((Code::NotFound, source::raw(&why.unwrap_or_default())))
    }

    /// Why the archive `src`, the file `path`, does not open.
    fn unsound(&self, src: Source, path: &[u8]) -> Option<String> {
        match PharArchive::parse(src, path, false) {
            Ok(arc) => self.claim_alias(&arc, None).err(),
            Err(why) => Some(why),
        }
    }

    /// Why `op` fails. (rhp's phar:// only reads: where php would write an
    /// archive, with phar.readonly off, the text is the one for a
    /// read-only one.)
    fn write_errors(&self, op: WriteOp, url: &[u8]) -> Vec<(Code, Vec<u8>)> {
        let quoted = |before: &str, after: &str| {
            [before.as_bytes(), b" \"", url, b"\"", after.as_bytes()].concat()
        };
        let readonly = |m: &str| {
            let msg =
                format!("phar error: {m} operations disabled by the php.ini setting phar.readonly");
            (Code::Readonly, msg.into_bytes())
        };
        match op {
            WriteOp::Unlink => match self.parse_url_error(url) {
                Some(why) => vec![
                    why,
                    (Code::UnlinkFailed, b"phar error: unlink failed".to_vec()),
                ],
                None => vec![readonly("write")],
            },
            // (phar_parse_url "wb", which refuses a read-only archive, and a
            // data archive too unless it is named by its full path)
            WriteOp::Rename(to) => {
                let data = split_fname(self, url, 2, 2)
                    .is_some_and(|(a, _)| a.starts_with(b"/") && self.is_open_data(&a));
                if data {
                    return vec![readonly("Write")];
                }
                let msg = [
                    b"phar error: cannot rename \"".as_slice(),
                    url,
                    b"\" to \"",
                    to,
                    b"\": invalid or non-writable url \"",
                    url,
                    b"\"",
                ];
                vec![(Code::InvalidUrl, msg.concat())]
            }
            WriteOp::Mkdir | WriteOp::Rmdir
                if split_fname(self, url, 2, 2)
                    .is_some_and(|(a, _)| !a.starts_with(b"/") && self.is_open_data(&a)) =>
            {
                vec![readonly("write")]
            }
            WriteOp::Mkdir | WriteOp::Rmdir if split_fname(self, url, 2, 2).is_none() => {
                let msg = match op {
                    WriteOp::Mkdir => quoted(
                        "phar error: cannot create directory",
                        ", no phar archive specified",
                    ),
                    _ => quoted(
                        "phar error: cannot remove directory",
                        ", no phar archive specified, or phar archive does not exist",
                    ),
                };
                vec![(Code::NotFound, msg)]
            }
            WriteOp::Mkdir | WriteOp::Rmdir => {
                let what = match op {
                    WriteOp::Mkdir => "phar error: cannot create directory",
                    _ => "phar error: cannot rmdir directory",
                };
                vec![(Code::Readonly, quoted(what, ", write operations disabled"))]
            }
        }
    }

    /// phar_parse_url's and phar_wrapper_open_url's errors. Archives are
    /// only read here: where php would write one (`phar.readonly` off), the
    /// open fails too, saying so.
    fn refusal(&self, url: &[u8], mode: &[u8]) -> Option<Vec<u8>> {
        let quote = |parts: &[&[u8]]| Some([b"phar error: ".as_slice(), &parts.concat()].concat());
        if mode.first() == Some(&b'a') {
            return quote(&[b"open mode append not supported"]);
        }
        let truncates = mode.first() == Some(&b'w');
        let for_create = if truncates { 2 } else { 0 };
        let Some((arch, entry)) = split_fname(self, url, 2, for_create) else {
            let name = url.get(7..).unwrap_or_default();
            if has_extension(name) {
                return quote(&[b"invalid url or non-existent phar \"", url, b"\""]);
            }
            return quote(&[
                b"no directory in \"",
                url,
                b"\", must have at least phar://",
                name,
                b"/ for root directory (always use full path to a new phar)",
            ]);
        };
        if writes(mode) {
            let readonly = crate::ini_value(b"phar.readonly")
                .flatten()
                .is_none_or(|v| crate::ini_parse_bool(&v));
            return quote(&[if readonly {
                b"write operations disabled by the php.ini setting phar.readonly"
            } else {
                b"writing through phar:// is not supported"
            }]);
        }
        let Some((arc, _)) = self.resolve(url) else {
            // phar_open_from_filename: why the archive is not sound (nothing
            // for a file that cannot be read)
            let src = Source::open(&arch)?;
            let actual = crate::zend::virtual_cwd::expand_filepath(&arch);
            return self.unsound(src, &actual).map(|why| source::raw(&why));
        };
        let file = &entry[1..];
        if file.is_empty() && !self.no_stub.take() {
            return quote(&[b"file \"\" in phar \"", &arch, b"\" must not be empty"]);
        }
        if let Err(what) = path_check(file) {
            return quote(&[b"invalid path \"", file, b"\" contains ", what.as_bytes()]);
        }
        let name = before_query(file);
        if arc.entries.get(name).is_some_and(|e| e.offset == LOST) {
            return quote(&[
                b"file \"",
                name,
                b"\" in phar \"",
                &arch,
                b"\" cannot be opened for reading, writable file pointers are open",
            ]);
        }
        match arc.open(name, true) {
            Err(why) if !why.is_empty() => return Some(source::raw(&why)),
            _ => {}
        }
        if arc.dirs.contains_key(before_query(file)) {
            return quote(&[b"path \"", before_query(file), b"\" is a directory"]);
        }
        quote(&[b"\"", file, b"\" is not a file in phar \"", &arch, b"\""])
    }
}

/// The offset of an entry whose contents php has thrown away
/// (buildFromIterator() that failed).
const LOST: usize = usize::MAX - 1;

/// What follows `phar://` in `url`.
fn after_scheme(url: &[u8]) -> Option<&[u8]> {
    let (scheme, rest) = url.split_at_checked(7)?;
    scheme.eq_ignore_ascii_case(b"phar://").then_some(rest)
}

/// Whether phar_wrapper_open_url opens an entry with `mode` for writing;
/// any other mode reads one that exists.
fn writes(mode: &[u8]) -> bool {
    mode.first() == Some(&b'w') || mode.starts_with(b"r+")
}

/// phar_path_check cuts an entry's name at `?`.
fn before_query(entry: &[u8]) -> &[u8] {
    entry.split(|&b| b == b'?').next().unwrap_or_default()
}

/// phar_path_check: the entry `path` names (without a leading slash, cut
/// at `?`), or what is wrong with it.
fn path_check(path: &[u8]) -> Result<&[u8], &'static str> {
    const ILLEGAL: &str = "illegal character";
    match path {
        b"." => return Err("current directory reference"),
        b".." => return Err("upper directory reference"),
        _ => {}
    }
    let name = |end: usize| &path[usize::from(end > 0 && path[0] == b'/')..end];
    let ends = |i: usize| matches!(path.get(i), None | Some(b'/' | 0));
    let mut at = 0;
    while let Some(&c) = path.get(at) {
        let rest = &path[at..];
        match c {
            b'/' if rest.starts_with(b"//") => return Err("double slash"),
            b'/' if rest.starts_with(b"/..") && ends(at + 3) => {
                return Err("upper directory reference")
            }
            b'/' if rest.starts_with(b"/.") && ends(at + 2) => {
                return Err("current directory reference")
            }
            b'\\' => return Err("back-slash"),
            b'*' => return Err("star"),
            b'?' => return Ok(name(at)),
            0..=0x19 => return Err(ILLEGAL),
            0x1A..=0x7F => at += 1,
            _ => {
                let len = match c {
                    0xC0..=0xDF => 2,
                    0xE0..=0xEF => 3,
                    _ => 4,
                };
                let char = rest.get(..len).ok_or(ILLEGAL)?;
                std::str::from_utf8(char).map_err(|_| ILLEGAL)?;
                at += len;
            }
        }
    }
    Ok(name(path.len()))
}

/// phar_path_is_magic_phar_ex
fn is_magic(path: &[u8]) -> bool {
    let path = path.strip_prefix(b"/").unwrap_or(path);
    path.strip_prefix(b".phar")
        .is_some_and(|rest| matches!(rest.first(), None | Some(b'/' | b'\\')))
}

/// Whether phar_detect_phar_fname_ext, failing on `name`, had an extension
/// in hand (`ext_str`): its last dot does not begin a segment.
fn has_extension(name: &[u8]) -> bool {
    if name.len() <= 1 || name.windows(3).any(|w| w == b"://") {
        return false;
    }
    match name[1..].iter().rposition(|&b| b == b'.') {
        Some(i) => name[i] != b'/',
        None => false,
    }
}

/// phar_fix_filepath: what follows an archive's name, `/` and the entry in
/// it, without empty, `.` and `..` segments. A path that is a single
/// segment stays as it is, however many slashes begin it.
fn fix_filepath(path: &[u8]) -> Vec<u8> {
    let after = path.strip_prefix(b"/").unwrap_or(path);
    let slashes = after.iter().take_while(|&&b| b == b'/').count();
    let first = &after[slashes..];
    if !first.contains(&b'/') && !first.is_empty() {
        return match first {
            b"." | b".." => b"/".to_vec(),
            _ if path.starts_with(b"/") => path.to_vec(),
            _ => [b"/", path].concat(),
        };
    }
    let mut out: Vec<&[u8]> = Vec::new();
    for seg in after.split(|&b| b == b'/') {
        match seg {
            b"" | b"." => {}
            b".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    [b"/", &out.join(&b"/"[..])[..]].concat()
}

/// phar_fix_filepath for a name in the directory `cwd` of an archive,
/// which php takes from there only if it begins with `./`.
fn fix_filepath_in(path: &[u8], cwd: &[u8]) -> Vec<u8> {
    if !path.starts_with(b"./") || path.len() == 2 {
        return fix_filepath(path);
    }
    let mut out = cwd.to_vec();
    for seg in path.split(|&b| b == b'/') {
        match seg {
            b"" | b"." => {}
            b".." => {
                while out.len() > 1 && out.last() != Some(&b'/') {
                    out.pop();
                }
                if out[0] == b'/' && out.len() > 1 {
                    out.pop();
                }
            }
            s => {
                if out.len() > 1 {
                    out.push(b'/');
                }
                out.extend_from_slice(s);
            }
        }
    }
    out
}

/// phar_wrapper_open_url for an include: the first file that runs from an
/// archive (its stub does not count) sets the directory that names are
/// looked up in.
pub fn included(host: &dyn Host, url: &[u8]) {
    let _ = with_phar_wrapper(host, |pw| {
        if pw.cwd.borrow().is_none() {
            if let Some((arc, entry)) = pw.resolve(url) {
                if arc.tar.is_none() || entry != b".phar/stub.php" {
                    let dir = entry.iter().rposition(|&b| b == b'/');
                    *pw.cwd.borrow_mut() = Some(dir.map(|i| entry[..i].to_vec()));
                }
            }
        }
        Ok(())
    });
}

/// phar_find_in_include_path: where a file that runs from an archive finds
/// `name` in it.
pub fn find_in_include_path(host: &mut dyn Host, name: &[u8]) -> Option<Vec<u8>> {
    let w = host.stream_wrapper(b"phar")?;
    let pw = w.as_any().downcast_ref::<PharWrapper>()?;
    let cwd = pw.cwd.borrow().clone()??;
    let file = host.executing_file()?;
    if !file.get(..7)?.eq_ignore_ascii_case(b"phar://") {
        return None;
    }
    let (arc, _) = pw.resolve(&file)?;
    let test = fix_filepath_in(name, &cwd);
    let test = test.strip_prefix(b"/").unwrap_or(&test);
    let base = [b"phar://", &arc.path[..], b"/"].concat();
    if arc.entries.contains_key(test) || arc.dirs.contains_key(test) {
        return Some([&base[..], test].concat());
    }
    let ini = host.ini_get(b"include_path").unwrap_or_default();
    let path = [&base[..], &cwd, b":", &ini].concat();
    crate::ext::standard::file::resolve_path(host, name, &path)
}

/// `__phar_leave()`: no file of an archive has run (Phar::webPhar()).
fn fn_phar_leave(host: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    with_phar_wrapper(host, |pw| {
        *pw.cwd.borrow_mut() = None;
        Ok(Value::Null)
    })
}

impl PharWrapper {
    /// The length of the registered archive key that `rest` (a `phar://` URL
    /// without the scheme) lies in, opening the archive by path if needed.
    fn archive_prefix_len(&self, rest: &[u8]) -> Option<usize> {
        if !self.has_archive_for(rest) {
            self.open_from_path(rest);
        }
        self.archives
            .borrow()
            .keys()
            .filter(|key| {
                rest == key.as_slice()
                    || (rest.len() > key.len() && rest.starts_with(key) && rest[key.len()] == b'/')
            })
            .map(|k| k.len())
            .max()
    }

    fn has_archive_for(&self, rest: &[u8]) -> bool {
        self.archives.borrow().keys().any(|key| {
            rest == key.as_slice()
                || (rest.len() > key.len() && rest.starts_with(key) && rest[key.len()] == b'/')
        })
    }

    /// php opens a phar on first access by filesystem path
    /// (`phar:///path/to/x.phar/entry`) without any `Phar::loadPhar`, when
    /// its name has an extension (phar_split_fname).
    fn open_from_path(&self, rest: &[u8]) {
        let Detected::Archive(end) = detect_ext(self, rest, 2, 0, false) else {
            return;
        };
        let name = &rest[..end];
        // (an archive that is open is not read again)
        let full = crate::zend::virtual_cwd::expand_filepath(name);
        let open = self.archives.borrow().get(&full).cloned();
        if let Some(arc) = open.filter(|a| a.path == full) {
            self.install(name, None, arc);
            return;
        }
        // phar_open_from_filename's open_basedir check (its phar error is
        // not modelled)
        if !crate::main::fopen_wrappers::check_queued(name, !self.quiet.get()) {
            return;
        }
        let Some(src) = Source::open(name) else {
            return;
        };
        let Ok(mut arc) = PharArchive::parse(src, name, !self.quiet.get()) else {
            return;
        };
        let real = crate::zend::virtual_cwd::realpath(name).unwrap_or_else(|| name.to_vec());
        arc.path = real.clone();
        if self.claim_alias(&arc, None).is_err() {
            return;
        }
        let arc = Rc::new(arc);
        self.install(&real, None, arc.clone());
        self.install(name, None, arc);
    }

    /// `phar://<alias>` with nothing after the alias: php treats a bare name
    /// as a filesystem path to the archive, so it is the archive root only
    /// when it names the phar file itself; a bare *alias* cannot be stat'd or
    /// opened (only `phar://<alias>/` is the root).
    fn is_bare_archive(&self, url: &[u8]) -> bool {
        after_scheme(url).is_some_and(|rest| {
            self.archives.borrow().contains_key(rest)
                && !crate::main::streams::sys_stat(rest, false).is_some_and(|s| s.is_regular)
        })
    }
}

impl StreamWrapper for PharWrapper {
    fn exists(&self, url: &[u8]) -> bool {
        if self.is_bare_archive(url) {
            return false;
        }
        match self.resolve(url) {
            Some((arc, entry)) => arc.entries.contains_key(&entry) || arc.has_dir(&entry),
            None => false,
        }
    }
    fn get_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        let Some((arc, entry)) = self.resolve(url) else {
            self.note_refusal(url, b"rb");
            return None;
        };
        let data = path_check(&entry).ok().and_then(|e| arc.read(e));
        if data.is_none() {
            self.note_refusal(url, b"rb");
        }
        data
    }
    fn include_contents(&self, url: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        let (arc, entry) = self.resolve(url)?;
        if !entry.is_empty() {
            return None;
        }
        // (a tar archive's stub is the entry .phar/stub.php)
        let stub = match arc.tar {
            Some(_) => {
                let stub = arc.read(b".phar/stub.php");
                self.no_stub.set(stub.is_none());
                stub?
            }
            None => arc.src.read_at(0, arc.halt_offset)?.into_owned(),
        };
        Some((arc.path.clone(), stub))
    }
    fn has_stream_opener(&self) -> bool {
        true
    }
    /// phar_wrapper_open_url
    fn open_stream(
        &self,
        _host: &mut dyn Host,
        url: &[u8],
        mode: &[u8],
        _ctx: &Value,
        _diags: &mut Vec<(i64, String)>,
    ) -> Result<Option<Option<OpsStream>>, Thrown> {
        if mode.first() != Some(&b'a') && !writes(mode) {
            if let Some((arc, entry)) = self.resolve(url) {
                let entry = path_check(&entry).unwrap_or_default();
                // (an archive that is written to changes under the stream)
                let contents = arc.contents(entry, true, true).ok();
                let contents = match self.is_writable(&arc) {
                    true => contents.and_then(|c| c.detach().ok()),
                    false => contents,
                };
                if let Some(contents) = contents {
                    return Ok(Some(Some({
                        let ops = EntryStream {
                            contents,
                            pos: 0,
                            stat: arc.entry_stat(entry, self.is_writable(&arc)),
                            names: Box::new((entry.to_vec(), arc.path.clone())),
                        };
                        let mut s = OpsStream::new(Box::new(ops), mode, url.to_vec());
                        s.wrapper_label = Some("phar");
                        s
                    })));
                }
            }
        }
        self.note_refusal(url, mode);
        Ok(Some(None))
    }
    fn stat(&self, url: &[u8]) -> Option<StatInfo> {
        if self.is_bare_archive(url) {
            return None;
        }
        let (arc, entry) = self.resolve(url)?;
        let writable = self.is_writable(&arc);
        if let Some(s) = arc.entry_stat(&entry, writable) {
            Some(s)
        } else if entry.is_empty() || arc.has_dir(&entry) {
            Some(arc.dir_stat(&entry, writable))
        } else {
            None
        }
    }
    fn opendir(&self, url: &[u8]) -> Option<Vec<Vec<u8>>> {
        if let Some((_, why)) = self.parse_url_error(url) {
            let mut msg = why;
            if !msg.is_empty() {
                msg.push(b'\n');
            }
            msg.extend_from_slice(b"phar url \"");
            msg.extend_from_slice(url);
            msg.extend_from_slice(b"\" is unknown");
            crate::main::streams::note_wrapper_error(rhp_values::text::lossless(&msg));
            return None;
        }
        if self.is_bare_archive(url) {
            return None;
        }
        let (arc, entry) = self.resolve(url)?;
        arc.list_dir(&entry)
    }
    fn canonical(&self, url: &[u8]) -> Option<Vec<u8>> {
        self.canonical_url(url)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// stream.c's phar_ops on an entry opened for reading.
struct EntryStream {
    contents: Contents,
    pos: usize,
    stat: Option<StatInfo>,
    /// The entry's name and its archive's.
    names: Box<(Vec<u8>, Vec<u8>)>,
}

impl StreamOps for EntryStream {
    fn label(&self) -> &'static str {
        "phar stream"
    }

    /// phar_stream_read
    fn read(&mut self, buf: &mut [u8], eof: &mut bool, _: &mut Vec<(i64, String)>) -> isize {
        let n = self.contents.read_at(self.pos, buf);
        self.pos += n;
        *eof = n == 0 && !buf.is_empty() || self.pos == self.contents.len;
        n as isize
    }

    /// phar_stream_write: the archive is open for reading.
    fn write(&mut self, data: &[u8]) -> isize {
        let (entry, archive) = &*self.names;
        crate::main::streams::plain_wrapper::write_refused(data.len());
        let msg = [
            format!(
                "phar error: Could not write {} characters to \"",
                data.len()
            )
            .as_bytes(),
            entry,
            b"\" in phar \"",
            archive,
            b"\"",
        ]
        .concat();
        stream_errors::push(StreamError::warning(Code::WriteFailed, OF_STREAM, msg));
        -1
    }

    fn can_seek(&self) -> bool {
        true
    }

    /// phar_stream_seek
    fn seek(&mut self, offset: i64, whence: i32, newoffs: &mut i64) -> i32 {
        let from = match whence {
            libc::SEEK_END => self.contents.len,
            libc::SEEK_CUR => self.pos,
            _ => 0,
        };
        match usize::try_from((from as i64).wrapping_add(offset)) {
            Ok(to) if to <= self.contents.len => {
                self.pos = to;
                *newoffs = to as i64;
                0
            }
            _ => -1,
        }
    }

    fn stat(&mut self) -> Option<StatInfo> {
        self.stat.clone()
    }

    fn close(&mut self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(true)
    }
}

/// Run `f` with the concrete `PharWrapper` behind the registered `phar://` entry.
fn with_phar_wrapper<R>(
    host: &dyn Host,
    f: impl FnOnce(&PharWrapper) -> Result<R, Thrown>,
) -> Result<R, Thrown> {
    let w = host
        .stream_wrapper(b"phar")
        .ok_or_else(|| Thrown::error("PharException", "phar:// wrapper is not registered"))?;
    let pw = w
        .as_any()
        .downcast_ref::<PharWrapper>()
        .ok_or_else(|| Thrown::error("PharException", "phar:// wrapper has the wrong type"))?;
    f(pw)
}

/// An operation of the phar:// wrapper that writes.
#[derive(Clone, Copy)]
pub(crate) enum WriteOp<'a> {
    Unlink,
    /// to this URL
    Rename(&'a [u8]),
    Mkdir,
    Rmdir,
}

/// The warnings of phar_wrapper_unlink, _rename, _mkdir and _rmdir, and
/// false.
pub(crate) fn write_refused(
    host: &mut dyn Host,
    fname: &str,
    op: WriteOp,
    url: &[u8],
) -> Result<Value, Thrown> {
    for (code, msg) in with_phar_wrapper(host, |pw| Ok(pw.write_errors(op, url)))? {
        if !msg.is_empty() {
            stream_errors::push(StreamError::warning(code, "phar", msg));
        }
    }
    stream_errors::settle(host, fname)?;
    Ok(Value::Bool(false))
}

// --- native builtins behind the Phar class ----------------------------------

/// The archive at `path`: a plain file stays on disk and is read as its
/// entries are used; anything else (a wrapper URL, a path open_basedir
/// governs) is read whole through the stream layer.
fn open_source(host: &mut dyn Host, path: &[u8]) -> Option<Source> {
    let plain = !path.windows(3).any(|w| w == b"://") && !crate::main::fopen_wrappers::active();
    if plain {
        if let Some(src) = Source::open(path) {
            return Some(src);
        }
    }
    host.stream_get_contents(path).map(Source::Mem)
}

/// The exception `e` with the names in its message as they are, UTF-8 or
/// not.
fn with_raw_names(host: &mut dyn Host, e: Thrown) -> Thrown {
    match e {
        Thrown::Error { class, message } => {
            let raw = source::raw(&message);
            if raw == message.as_bytes() {
                Thrown::Error { class, message }
            } else {
                crate::zend::zpp::error_bytes(host, class, &raw)
            }
        }
        e => e,
    }
}

/// `Phar::mapPhar($alias)`: parse the currently-running phar (the top-level
/// script) and register `$alias` → the archive.
fn fn_phar_mapphar(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let r = phar_mapphar(host, args);
    r.map_err(|e| with_raw_names(host, e))
}

fn phar_mapphar(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    use crate::ext::tokenizer::{
        ids::T_HALT_COMPILER,
        lexer::{tokenize, Tok},
    };
    let alias = args
        .first()
        .map(|v| conv::to_string_bytes(&deref(v)))
        .filter(|a| !a.is_empty());
    // php's phar_open_executed_filename: the file currently executing.
    let path = host.executing_file().ok_or_else(|| {
        Thrown::error(
            "PharException",
            "cannot initialize a phar outside of PHP execution",
        )
    })?;
    let src = open_source(host, &path)
        .ok_or_else(|| Thrown::error("PharException", "cannot read the running phar"))?;
    let mapped = with_phar_wrapper(host, |pw| {
        Ok(pw.map_phar(&path, alias.as_deref(), src).map(|_| ()))
    })?;
    if let Err(mut e) = mapped {
        // (php asks first whether __COMPILER_HALT_OFFSET__ is defined)
        let code = open_source(host, &path).and_then(|s| Some(s.read_at(0, s.len())?.into_owned()));
        let halts = |t: &Tok| t.id == T_HALT_COMPILER;
        if code.is_some_and(|c| !tokenize(&c).iter().any(halts)) {
            e = "__HALT_COMPILER(); must be declared in a phar".to_string();
        }
        return Err(Thrown::error("PharException", e));
    }
    Ok(Value::Bool(true))
}

/// `Phar::loadPhar($filename, $alias)`: load an external phar by path.
fn fn_phar_loadphar(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let r = phar_loadphar(host, args);
    r.map_err(|e| with_raw_names(host, e))
}

fn phar_loadphar(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let filename = crate::ext::standard::file::path_param(args, 0, "Phar::loadPhar", "filename")?;
    let alias = alias_arg(args.get(1));
    let opened = open_existing(host, &filename, alias.as_deref());
    crate::flush_stream_diags(host, "Phar::loadPhar")?;
    match opened {
        Ok(Some(_)) => Ok(Value::Bool(true)),
        Ok(None) => Err(Thrown::error(
            "PharException",
            format!(
                "unable to open phar for reading \"{}\"",
                rhp_values::text::lossless(&filename)
            ),
        )),
        Err(e) => Err(Thrown::error("PharException", e)),
    }
}

/// PHAR_G(readonly).
fn readonly() -> bool {
    crate::ini_value(b"phar.readonly")
        .flatten()
        .is_some_and(|v| crate::ini_parse_bool(&v))
}

/// What phar_open_parsed_phar says of an archive without a stub.
const USE: &str =
    "is not a phar archive. Use PharData::__construct() for a standard zip or tar archive";

/// What phar_compile_file has compiled instead of a file.
pub enum Compiled {
    /// This code: an archive's stub, or the file decompressed.
    Code(Vec<u8>),
    /// The file itself: its stub at this URL does not open, for this reason
    /// or what the wrapper says.
    NoStub(Vec<u8>, Option<String>),
}

/// phar_compile_file: a file with `.phar` in its name that is a tar or zip
/// archive runs its stub, a phar compressed as a whole the phar in it.
pub fn compiled(host: &mut dyn Host, path: &[u8]) -> Option<Compiled> {
    let has = |what: &[u8]| path.windows(what.len()).any(|w| w == what);
    if !has(b".phar") || has(b"://") {
        return None;
    }
    let known = with_phar_wrapper(host, |pw| Ok(pw.archives.borrow().contains_key(path)));
    let arc = open_existing(host, path, None).ok()??;
    if arc.tar.is_none() {
        let src = arc.src.clone();
        return (arc.compression != 0)
            .then(|| src.read_at(0, src.len()).map(|c| c.into_owned()))?
            .map(Compiled::Code);
    }
    let stub = match arc.tar {
        Some(true) => arc.read(b".phar/stub.php"),
        _ => None,
    };
    Some(match stub {
        Some(stub) => Compiled::Code(stub),
        None if readonly() && known.is_ok_and(|k| k) => return None,
        None => Compiled::NoStub(
            [b"phar://", path, b"/.phar/stub.php"].concat(),
            readonly().then(|| format!("'{}' {USE}", String::from_utf8_lossy(path))),
        ),
    })
}

/// An optional alias argument; an empty one is none.
fn alias_arg(v: Option<&Value>) -> Option<Vec<u8>> {
    v.map(|v| conv::to_string_bytes(&deref(v)))
        .filter(|a| !a.is_empty())
}

/// The archive in file `fname`, opened if this is its first use; `None`
/// when the file cannot be opened, an error when it is not a sound phar.
fn open_existing(
    host: &mut dyn Host,
    fname: &[u8],
    alias: Option<&[u8]>,
) -> Result<Option<Rc<PharArchive>>, String> {
    // phar_open_parsed_phar: an archive already open is not read again
    let real = crate::zend::virtual_cwd::expand_filepath(fname);
    let known = with_phar_wrapper(host, |pw| {
        let m = pw.archives.borrow();
        Ok(m.get(fname).or_else(|| m.get(&real)).cloned())
    })
    .map_err(|_| "phar:// wrapper is not registered".to_string())?;
    if let Some(arc) = known {
        if alias.is_none_or(|a| a == &arc.alias[..]) {
            return Ok(Some(arc));
        }
    }
    let Some(src) = open_source(host, fname) else {
        return Ok(None);
    };
    let mut out = Err(String::new());
    let _ = with_phar_wrapper(host, |pw| {
        out = pw.map_phar(&real, alias, src).map(Some);
        Ok(())
    });
    out
}

/// phar_check_str and phar_analyze_path: whether the extension `ext` (up
/// to `end` of `fname`) is one an archive may have, and the file it ends in
/// exists (`for_create` 0) or could be made (1: and does not exist, 2:
/// either).
fn check_ext(
    pw: &PharWrapper,
    fname: &[u8],
    (ext, end): (usize, usize),
    executable: u8,
    for_create: u8,
) -> bool {
    if end - ext >= 50 {
        return false;
    }
    let tail = &fname[ext..];
    let at = |i: usize| tail.get(i).copied();
    let phar = tail.windows(5).position(|w| w == b".phar");
    let ends = |p: usize| matches!(at(p + 5), None | Some(b'/' | b'.'));
    let slash_before = |p: usize| ext + p > 0 && fname[ext + p - 1] == b'/';
    let ok = if executable == 1 {
        phar.is_some_and(|p| !(p != 0 && slash_before(p)) && p + 5 <= end - ext && ends(p))
    } else {
        let is_phar = phar.is_some_and(|p| !slash_before(p) && ends(p));
        !(executable == 0 && is_phar) && !matches!(at(1), None | Some(b'.' | b'/'))
    };
    if !ok {
        return false;
    }
    let file = &fname[..end];
    // phar_analyze_path: an archive that is open may have no file yet
    let real = crate::zend::virtual_cwd::expand_filepath(file);
    if pw
        .archives
        .borrow()
        .get(&real)
        .is_some_and(|a| a.path == real)
    {
        return true;
    }
    if let Some(st) = pw.stat_path(file) {
        return !st.is_dir && for_create != 1;
    }
    if for_create == 0 {
        return false;
    }
    let dir = match real.iter().rposition(|&b| b == b'/') {
        Some(0) => b"/",
        Some(i) => &real[..i],
        None => return false,
    };
    pw.stat_path(dir).is_some_and(|s| s.is_dir)
}

impl PharWrapper {
    /// php_stream_stat_path, which open_basedir governs.
    fn stat_path(&self, path: &[u8]) -> Option<StatInfo> {
        crate::main::fopen_wrappers::check_queued(path, !self.quiet.get())
            .then(|| crate::main::streams::sys_stat(path, true))?
    }
}

/// What phar_detect_phar_fname_ext finds in a file name.
enum Detected {
    /// The archive's name ends here.
    Archive(usize),
    /// The first segment, this long, is an alias.
    Alias(usize),
    Url,
    None,
}

/// phar_detect_phar_fname_ext. `executable`: 0 for data archives, 1 for
/// phars, 2 for either.
fn detect_ext(
    pw: &PharWrapper,
    fname: &[u8],
    executable: u8,
    for_create: u8,
    complete: bool,
) -> Detected {
    if fname.len() <= 1 {
        return Detected::None;
    }
    let m = pw.archives.borrow();
    if let Some(p) = fname.iter().position(|&b| b == b'/').filter(|&p| p > 0) {
        if fname[p - 1] == b':' && fname.get(p + 1) == Some(&b'/') {
            return Detected::Url;
        }
        if m.get(&fname[..p]).is_some_and(|a| a.path != fname[..p]) {
            return Detected::Alias(p);
        }
    }
    // the archives open already
    let open = m
        .iter()
        .filter(|(k, a)| a.path == **k)
        .find(|(k, _)| {
            fname == &k[..]
                || (!complete && fname.starts_with(k) && fname.get(k.len()) == Some(&b'/'))
        })
        .map(|(k, a)| (k.len(), a.tar == Some(false)));
    if let Some((len, data)) = open {
        return if executable == 2 || data == (executable == 0) {
            Detected::Archive(len)
        } else {
            Detected::None
        };
    }
    let mut from = 1;
    while let Some(p) = fname[from..].iter().position(|&b| b == b'.') {
        let dot = from + p;
        from = dot + 1;
        // a dot file is no extension
        if fname[dot - 1] == b'/' {
            continue;
        }
        let end = fname[dot..]
            .iter()
            .position(|&b| b == b'/')
            .map(|i| dot + i);
        if check_ext(
            pw,
            fname,
            (dot, end.unwrap_or(fname.len())),
            executable,
            for_create,
        ) {
            return Detected::Archive(end.unwrap_or(fname.len()));
        }
        if end.is_none() {
            return Detected::None;
        }
    }
    Detected::None
}

/// phar_split_fname: a name (with or without `phar://`) as its archive and
/// the entry in it, `/` when it has none.
fn split_fname(
    pw: &PharWrapper,
    fname: &[u8],
    executable: u8,
    for_create: u8,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let name = match fname.get(..7) {
        Some(p) if p.eq_ignore_ascii_case(b"phar://") => &fname[7..],
        _ => fname,
    };
    let (Detected::Archive(end) | Detected::Alias(end)) =
        detect_ext(pw, name, executable, for_create, false)
    else {
        return None;
    };
    Some((name[..end].to_vec(), fix_filepath(&name[end..])))
}

impl PharWrapper {
    /// Phar::__construct's reading of its file name: the archive's file,
    /// the entry in it (empty without one), and what
    /// phar_open_or_create_filename makes of the file's name.
    fn recognise(&self, fname: Vec<u8>, executable: u8) -> (Vec<u8>, Vec<u8>, Detected) {
        let (fname, entry) =
            split_fname(self, &fname, executable, 2).unwrap_or((fname, Vec::new()));
        let found = match detect_ext(self, &fname, executable, 0, true) {
            Detected::Archive(n) => Detected::Archive(n),
            _ => detect_ext(self, &fname, executable, 1, true),
        };
        (fname, entry, found)
    }
}

/// Whether phar_open_or_create_filename goes by the extension of `fname`
/// and takes the file for a tar (`tar`) or a zip archive, executable or not.
fn named_like(fname: &[u8], what: &[u8]) -> bool {
    let base = fname.rsplit(|&b| b == b'/').next().unwrap_or_default();
    let dot = base.iter().skip(1).position(|&b| b == b'.');
    let ext = dot.map_or(&b""[..], |i| &base[i + 1..]);
    let at = ext.iter().position(|b| Some(b) == what.first());
    ext.len() > 3 && at.is_some_and(|at| ext[at..].starts_with(what))
}

/// phar_open_or_create_filename's error for a name that is no archive's.
fn not_recognised(fname: &[u8], found: &Detected) -> String {
    let shown = String::from_utf8_lossy(fname);
    match found {
        Detected::Url => format!(
            "Cannot create a phar archive from a URL like \"{shown}\". Phar objects can only be created from local files"
        ),
        _ => format!(
            "Cannot create phar '{shown}', file extension (or combination) not recognised or the directory does not exist"
        ),
    }
}

/// `__phar_path(string $name): array|string`: phar_path_check's path in an
/// array, or its error.
fn fn_phar_path(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = conv::to_string_bytes(&deref(&args[0]));
    Ok(match path_check(&name) {
        Ok(path) => {
            let mut a = PhpArray::new();
            a.push(Value::str(path));
            Value::Array(a)
        }
        Err(e) => Value::str(e),
    })
}

/// `__phar_fix_path(string $path): string`: phar_fix_filepath.
fn fn_phar_fix_path(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    Ok(Value::str(fix_filepath(&path)))
}

/// `__phar_unserialize(string $data, array $options, string $method)`:
/// phar_metadata_tracker_unserialize_or_copy.
fn fn_phar_unserialize(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = conv::to_string_bytes(&deref(&args[2]));
    let method = String::from_utf8_lossy(&method);
    let own = method.replace("PharData::", "Phar::");
    crate::ext::standard::var::unserialize_with_options(host, &args[..2], &method, &own)
}

/// `__phar_expand(string $path): string`: expand_filepath.
fn fn_phar_expand(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    let mut full = crate::zend::virtual_cwd::expand_filepath(&path);
    while full.len() > 1 && full.ends_with(b"/") {
        full.pop();
    }
    Ok(Value::str(full))
}

/// `__phar_basedir($method, $path)`: php_check_open_basedir.
fn fn_phar_basedir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = conv::to_string_bytes(&deref(&args[0]));
    let path = conv::to_string_bytes(&deref(&args[1]));
    let method = String::from_utf8_lossy(&method);
    crate::main::fopen_wrappers::check(host, &method, &path, true).map(Value::Bool)
}

/// `__phar_open($filename, $alias)`: Phar::__construct's archive, opened
/// and with its signature checked, as `[path, entry]`.
fn fn_phar_open(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let r = phar_open(host, args);
    r.map_err(|e| with_raw_names(host, e))
}

fn phar_open(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const CTOR: &str = "Phar::__construct";
    let fname = crate::ext::standard::file::path_param(args, 0, CTOR, "filename")?;
    let alias = alias_arg(args.get(1));
    let refuse = |e: String| Thrown::error("UnexpectedValueException", e);
    let (fname, entry, found) = with_phar_wrapper(host, |pw| Ok(pw.recognise(fname, 1)))?;
    crate::flush_stream_diags(host, CTOR)?;
    let shown = String::from_utf8_lossy(&fname).into_owned();
    // (an alias names an archive that is open, as the name of an executable
    // one does)
    let alias_known = with_phar_wrapper(host, |pw| {
        let m = pw.archives.borrow();
        let named = |a: &Rc<PharArchive>| a.tar != Some(false) || a.path != fname;
        Ok(m.get(&fname).is_some_and(named))
    })?;
    if !matches!(found, Detected::Archive(_)) && !alias_known {
        return Err(refuse(not_recognised(&fname, &found)));
    }
    let real = crate::zend::virtual_cwd::expand_filepath(&fname);
    let known = with_phar_wrapper(host, |pw| Ok(pw.archives.borrow().contains_key(&real)))?;
    let opened = open_existing(host, &fname, alias.as_deref());
    crate::flush_stream_diags(host, CTOR)?;
    let readonly = readonly();
    let Some(arc) = opened.map_err(refuse)? else {
        return Err(refuse(if readonly {
            format!("creating archive \"{shown}\" disabled by the php.ini setting phar.readonly")
        } else {
            format!("creating archive \"{shown}\" is not supported")
        }));
    };
    if arc.tar == Some(false) {
        if !known && !named_like(&fname, b"zip") && !named_like(&fname, b"tar") {
            let why = "Phar class can only be used for executable tar and zip archives";
            return Err(refuse(why.to_string()));
        }
        if readonly && known {
            return Err(refuse(format!("'{shown}' {USE}")));
        }
        if readonly {
            // (it opens, and is refused when the iterator asks for it)
            let path = String::from_utf8_lossy(&arc.path);
            let at = String::from_utf8_lossy(if entry.is_empty() { b"/" } else { &entry });
            return Err(refuse(format!(
                "RecursiveDirectoryIterator::__construct(): Failed to open directory: '{path}' {USE}\nphar url \"phar://{path}{at}\" is unknown"
            )));
        }
    }
    if !readonly {
        with_phar_wrapper(host, |pw| {
            pw.note_writable(&arc.path);
            Ok(())
        })?;
    }
    let mut a = PhpArray::new();
    a.push(Value::str(arc.path.clone()));
    a.push(Value::str(entry));
    Ok(Value::Array(a))
}

/// `__phar_info($path)`: what the Phar object's getters tell of an open
/// archive.
fn fn_phar_info(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    let arc = with_phar_wrapper(host, |pw| Ok(pw.archives.borrow().get(&path).cloned()))?;
    let Some(arc) = arc else {
        return Ok(Value::Null);
    };
    let mut a = PhpArray::new();
    let mut put = |k: &str, v: Value| a.insert(ArrayKey::from_bytes(k.as_bytes()), v);
    put(
        "alias",
        Value::str(if arc.alias.is_empty() {
            arc.path.clone()
        } else {
            arc.alias.clone()
        }),
    );
    put("count", Value::Int(arc.count as i64));
    put(
        "version",
        // (php sets none for a tar or zip archive it reads)
        Value::str(match arc.format() {
            1 => format!(
                "{}.{}.{}",
                arc.version >> 12,
                (arc.version >> 8) & 0xF,
                (arc.version >> 4) & 0xF
            ),
            _ => String::new(),
        }),
    );
    put("compression", Value::Int(i64::from(arc.compression)));
    put("meta", Value::str(arc.meta.clone()));
    put("format", Value::Int(arc.format()));
    put("data", Value::Bool(arc.tar == Some(false)));
    put("stub", Value::Int(arc.halt_offset as i64));
    if let Some((kind, sig)) = &arc.signature {
        put("hash", Value::str(signature_hex(sig)));
        put("hash_type", Value::str(signature_name(*kind)));
    }
    Ok(Value::Array(a))
}

/// php's `phar_hex_str`.
fn signature_hex(sig: &[u8]) -> String {
    sig.iter().map(|b| format!("{b:02X}")).collect()
}

/// `Phar::getSignature()`'s `hash_type`.
fn signature_name(kind: u32) -> &'static str {
    match kind {
        0x0001 => "MD5",
        0x0002 => "SHA-1",
        0x0003 => "SHA-256",
        0x0004 => "SHA-512",
        0x0010 => "OpenSSL",
        0x0011 => "OpenSSL_SHA256",
        _ => "OpenSSL_SHA512",
    }
}

/// `__phar_stub($path)`: the archive's stub.
fn fn_phar_stub(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    let arc = with_phar_wrapper(host, |pw| Ok(pw.archives.borrow().get(&path).cloned()))?;
    let stub = arc.and_then(|a| match a.tar {
        Some(_) => a.unpacked(a.entries.get(&b".phar/stub.php"[..])?),
        None => a.src.read_at(0, a.halt_offset).map(|s| s.into_owned()),
    });
    Ok(stub.map_or(Value::Bool(false), Value::str))
}

/// `__phar_default_stub(string $index, string $web)`: phar_get_stub. The
/// text is what php's own stub.h makes, which is generated from its
/// shortarc.php.
fn fn_default_stub(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let mut rest: &[u8] = include_bytes!("default_stub.txt");
    let index = conv::to_string_bytes(&deref(&args[0]));
    let web = conv::to_string_bytes(&deref(&args[1]));
    let marks: [&[u8]; 3] = [b"@@WEB@@", b"@@INDEX@@", b"@@LEN@@"];
    let fixed = rest.len() - marks.iter().map(|m| m.len()).sum::<usize>();
    // (php counts four digits of the length, and both names' final NUL)
    let len = (fixed + 4 + index.len() + web.len() + 2).to_string();
    let mut out = Vec::with_capacity(fixed + 1024);
    for (mark, text) in marks.into_iter().zip([&web[..], &index, len.as_bytes()]) {
        let at = rest.windows(mark.len()).position(|w| w == mark);
        let (before, after) = rest.split_at(at.unwrap_or(rest.len()));
        out.extend_from_slice(before);
        out.extend_from_slice(text);
        rest = after.get(mark.len()..).unwrap_or_default();
    }
    out.extend_from_slice(rest);
    Ok(Value::str(out))
}

/// `__phar_entry($url)`: PharFileInfo's entry, `[archive, entry, null for a
/// directory other entries are in, the metadata of one that is an entry
/// itself, or [compressed size, crc32, flags, metadata, crc checked]]`.
fn fn_phar_entry(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let r = phar_entry(host, args);
    r.map_err(|e| with_raw_names(host, e))
}

fn phar_entry(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let url =
        crate::ext::standard::file::path_param(args, 0, "PharFileInfo::__construct", "filename")?;
    let shown = String::from_utf8_lossy(&url).into_owned();
    let refuse = |e: String| Thrown::error("RuntimeException", e);
    let split = if url.starts_with(b"phar://") {
        with_phar_wrapper(host, |pw| Ok(split_fname(pw, &url, 2, 0)))?
    } else {
        None
    };
    let Some((arch, entry)) = split else {
        return Err(refuse(format!(
            "'{shown}' is not a valid phar archive URL (must have at least phar://filename.phar)"
        )));
    };
    let opened = open_existing(host, &arch, None);
    crate::flush_stream_diags(host, "PharFileInfo::__construct")?;
    let arc = opened
        .and_then(|a| {
            a.ok_or_else(|| {
                format!(
                    "unable to open phar for reading \"{}\"",
                    String::from_utf8_lossy(&arch)
                )
            })
        })
        .map_err(|e| refuse(format!("Cannot open phar file '{shown}': {e}")))?;
    let missing = |why: String| {
        refuse(format!(
            "Cannot access phar file entry '{}' in archive '{}'{why}",
            source::shown(&entry),
            String::from_utf8_lossy(&arch)
        ))
    };
    // phar_get_entry_info_dir
    if is_magic(&entry) {
        let why = "cannot directly access magic \".phar\" directory or files within it";
        return Err(missing(format!(", phar error: {why}")));
    }
    let name = path_check(&entry).map_err(|what| {
        missing(format!(
            ", phar error: invalid path \"{}\" contains {what}",
            source::shown(&entry)
        ))
    })?;
    let info = match arc.entries.get(name) {
        Some(e) => {
            let mut a = PhpArray::new();
            a.push(Value::Int(e.csize as i64));
            a.push(Value::Int(i64::from(e.crc32)));
            a.push(Value::Int(i64::from(e.flags)));
            a.push(Value::str(e.meta.clone()));
            // (a zip's entry is checked when it is read)
            a.push(Value::Bool(
                !arc.zip && (arc.signature.is_some() || arc.tar.is_some()),
            ));
            Value::Array(a)
        }
        // (one that is in the manifest itself has metadata)
        None if arc.dirs.contains_key(name) => {
            Value::str(arc.dir_meta.get(name).cloned().unwrap_or_default())
        }
        None if !name.is_empty() && arc.has_dir(name) => Value::Null,
        None => return Err(missing(String::new())),
    };
    let mut a = PhpArray::new();
    a.push(Value::str(arc.path.clone()));
    a.push(Value::str(name.to_vec()));
    a.push(info);
    Ok(Value::Array(a))
}

/// `__phar_has(string $file, string $name): ?bool`: whether the archive has
/// an entry of that very name; null for a directory other entries are in.
fn fn_phar_has(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    let name = conv::to_string_bytes(&deref(&args[1]));
    with_phar_wrapper(host, |pw| {
        let m = pw.archives.borrow();
        let Some(arc) = m.get(&path) else {
            return Ok(Value::Bool(false));
        };
        Ok(
            if arc.entries.contains_key(&name) || arc.dirs.contains_key(&name) {
                Value::Bool(true)
            } else if !name.is_empty() && !name.ends_with(b"/") && arc.has_dir(&name) {
                Value::Null
            } else {
                Value::Bool(false)
            },
        )
    })
}

/// `__phar_request()`: the request's method and the executing file, or null
/// when a SAPI has no request.
fn fn_phar_request(host: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    let method = host.request_info().and_then(|r| r.method.clone());
    let (Some(method), Some(file)) = (method, host.executing_file()) else {
        return Ok(Value::Null);
    };
    let mut r = PhpArray::new();
    r.push(Value::str(method));
    r.push(Value::str(file));
    Ok(Value::Array(r))
}

/// `__phar_file_size(string $file, string $name)`: the size of the entry
/// `$name`, null if it is not a file.
fn fn_phar_file_size(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    let name = conv::to_string_bytes(&deref(&args[1]));
    with_phar_wrapper(host, |pw| {
        let arc = pw.archives.borrow().get(&path).cloned();
        let size = arc.and_then(|a| Some(a.entries.get(&name)?.usize_));
        Ok(size.map_or(Value::Null, |n| Value::Int(n as i64)))
    })
}

/// `__phar_send(string $file, string $name)`: prints an entry; returns what
/// is wrong with it.
fn fn_phar_send(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    let name = conv::to_string_bytes(&deref(&args[1]));
    let contents = with_phar_wrapper(host, |pw| {
        let arc = pw.archives.borrow().get(&path).cloned();
        Ok(arc.map(|a| a.contents(&name, false, true)))
    })?;
    match contents {
        Some(Ok(contents)) => {
            let mut buf = [0; 8192];
            let mut pos = 0;
            loop {
                let n = contents.read_at(pos, &mut buf);
                if n == 0 {
                    return Ok(Value::Null);
                }
                host.write_out(&buf[..n]);
                pos += n;
            }
        }
        Some(Err(why)) => Ok(Value::str(source::raw(&why))),
        None => Ok(Value::Null),
    }
}

/// `Phar::isValidPharFilename($filename, $executable)`.
fn fn_phar_valid_filename(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let class = conv::to_string_bytes(&deref(&args[2]));
    let fname = crate::ext::standard::file::path_param(
        args,
        0,
        &format!("{}::isValidPharFilename", String::from_utf8_lossy(&class)),
        "filename",
    )?;
    let executable = u8::from(conv::to_bool(&deref(&args[1])));
    with_phar_wrapper(host, |pw| {
        Ok(Value::Bool(matches!(
            detect_ext(pw, &fname, executable, 2, true),
            Detected::Archive(_)
        )))
    })
}

/// `Phar::running($retphar)`: when the currently executing file is inside a
/// phar (`phar://<archive>/<entry>`), the `phar://<archive>` URL (or, with
/// `$retphar = false`, the archive path); otherwise "".
fn fn_phar_running(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let retphar = args
        .first()
        .map(|v| conv::to_bool(&deref(v)))
        .unwrap_or(true);
    let Some(fname) = host.executing_file() else {
        return Ok(Value::str(""));
    };
    if fname.len() < 7 || !fname[..7].eq_ignore_ascii_case(b"phar://") {
        return Ok(Value::str(""));
    }
    let rest = &fname[7..];
    let arch_len = with_phar_wrapper(host, |pw| Ok(pw.archive_prefix_len(rest)))?;
    Ok(match arch_len {
        Some(n) if retphar => Value::str(&fname[..n + 7]),
        Some(n) => Value::str(&rest[..n]),
        None => Value::str(""),
    })
}

pub fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__phar_mapphar", fn_phar_mapphar, 0, Some(2)),
            ("__phar_loadphar", fn_phar_loadphar, 1, Some(2)),
            ("__phar_open", fn_phar_open, 2, Some(2)),
            ("__phar_info", fn_phar_info, 1, Some(1)),
            ("__phar_stub", fn_phar_stub, 1, Some(1)),
            ("__phar_entry", fn_phar_entry, 1, Some(1)),
            ("__phar_valid_filename", fn_phar_valid_filename, 3, Some(3)),
            ("__phar_running", fn_phar_running, 0, Some(1)),
            ("__phar_path", fn_phar_path, 1, Some(1)),
            ("__phar_fix_path", fn_phar_fix_path, 1, Some(1)),
            ("__phar_basedir", fn_phar_basedir, 2, Some(2)),
            ("__phardata_open", tar::fn_open, 3, Some(3)),
            ("__phar_unserialize", fn_phar_unserialize, 3, Some(3)),
            ("__phar_expand", fn_phar_expand, 1, Some(1)),
            ("__phar_leave", fn_phar_leave, 0, Some(0)),
            ("__phar_request", fn_phar_request, 0, Some(0)),
            ("__phar_file_size", fn_phar_file_size, 2, Some(2)),
            ("__phar_send", fn_phar_send, 2, Some(2)),
            ("__phar_has", fn_phar_has, 2, Some(2)),
            ("__phar_entries", tar::fn_entries, 1, Some(1)),
            ("__phar_content", tar::fn_content, 3, Some(3)),
            ("__phar_refs", tar::fn_refs, 2, Some(2)),
            ("__phar_load", tar::fn_load, 1, Some(1)),
            ("__phar_forget", tar::fn_forget, 1, Some(1)),
            ("__phar_default_stub", fn_default_stub, 2, Some(2)),
            ("__phardata_read", tar::fn_read, 4, Some(4)),
            ("__phardata_sync", tar::fn_sync, 3, Some(3)),
            ("__phardata_save", tar::fn_save, 8, Some(8)),
            ("__phardata_extract", tar::fn_extract, 4, Some(4)),
            ("__phardata_mkdir", tar::fn_mkdir, 3, Some(3)),
        ],
    );
}

pub fn wrappers() -> Vec<WrapperReg> {
    vec![WrapperReg {
        scheme: "phar",
        factory: || Rc::new(PharWrapper::new()),
    }]
}

/// The `Phar` class (read-only subset) + `PharException`. Static methods delegate
/// to the module's native `__phar_*` builtins (the GMP/DateTime idiom).
pub const PRELUDE_PHP: &str = include_str!("prelude.php");
