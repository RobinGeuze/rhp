//! Tar-based `PharData` archives (php-src `ext/phar/tar.c`): reading a
//! (gzip / bzip2 compressed) tar into its entries and writing one back with
//! phar's own header layout (`phar_tar_writeheaders_int`: ustar magic, mode /
//! size / mtime as 7/11/11 octal digits, uid/gid left empty, names over 100
//! bytes split into `prefix`), followed by the two zero blocks. A gzip'd
//! archive is deflated like php's `zlib.deflate` stream filter (window 31).

use std::collections::HashMap;
use std::rc::Rc;

use rhp_values::{ArrayKey, PhpArray, Value};

use super::{
    check_signature, hash_prefix, signature_hex, signature_name, Detected, PharArchive, Source,
};
use crate::main::streams::stream_errors::{self, Code, StreamError};
use crate::{Host, Thrown};

/// One archive entry, in manifest order.
pub struct Entry {
    pub name: Vec<u8>,
    pub content: Vec<u8>,
    pub mtime: i64,
    pub mode: u32,
    /// The header's type flag: `0` a file, `5` a directory, `1` and `2`
    /// links to the entry `link`.
    pub kind: u8,
    pub link: Vec<u8>,
    /// Where the content is in the tar.
    pub offset: usize,
}

/// `Phar::GZ` / `Phar::BZ2`.
pub const GZ: i64 = 4096;
pub const BZ2: i64 = 8192;

/// phar_tar_number
fn octal(field: &[u8]) -> u32 {
    field
        .iter()
        .skip_while(|&&c| c == b' ')
        .take_while(|c| matches!(c, b'0'..=b'7'))
        .fold(0u32, |n, c| {
            n.wrapping_mul(8).wrapping_add(u32::from(c - b'0'))
        })
}

/// phar_tar_size: none for GNU's binary sizes and anything that is not one
/// octal number.
fn entry_size(field: &[u8]) -> Option<usize> {
    let blank = |c: &u8| matches!(c, b' ' | 0);
    let start = field.iter().position(|&c| c != b' ')?;
    let digits = &field[start..];
    let end = digits
        .iter()
        .position(|c| !matches!(c, b'0'..=b'7'))
        .unwrap_or(digits.len());
    if !digits[end..].iter().all(blank) {
        return None;
    }
    let n = digits[..end]
        .iter()
        .fold(0u64, |n, c| n * 8 + u64::from(c - b'0'));
    (n <= u64::from(u32::MAX - 511)).then_some(n as usize)
}

pub fn cstr(field: &[u8]) -> &[u8] {
    let end = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    &field[..end]
}

const CHECKSUM: std::ops::Range<usize> = 148..156;

/// phar_tar_checksum of the header's first `len` bytes, the checksum itself
/// taken for blanks.
fn checksum(header: &[u8], len: usize) -> u32 {
    let sum = |b: &[u8]| b.iter().map(|&b| u32::from(b)).sum::<u32>();
    sum(&header[..CHECKSUM.start]) + 8 * u32::from(b' ') + sum(&header[CHECKSUM.end..len])
}

/// phar_is_tar, for the first bytes of the file `path`: a sound tar header,
/// or a name that says the file is a (broken) tar.
pub fn is_tar(head: &[u8], path: &[u8]) -> bool {
    let Some(head) = head.get(..512).filter(|h| !h.starts_with(b"<?php")) else {
        return false;
    };
    if octal(&head[CHECKSUM]) == checksum(head, 512) {
        return true;
    }
    let base = path.iter().rposition(|&b| b == b'/').unwrap_or(0);
    let base = &path[base..];
    base.windows(4)
        .position(|w| w == b".tar")
        .is_some_and(|i| matches!(base.get(i + 4), None | Some(b'.')))
}

/// A tar archive that was read.
pub struct Tar {
    pub entries: Vec<Entry>,
    /// `.phar/signature.bin`, checked: its type and the signature.
    pub signature: Option<(u32, Vec<u8>)>,
    /// Whether it is an executable phar.
    pub has_stub: bool,
}

/// phar_parse_tarfile: the entries of the (decompressed) tar `raw`, the
/// file `path`; or php's error.
pub fn read(src: &Source, raw: &[u8], path: &[u8]) -> Result<Tar, String> {
    let shown = String::from_utf8_lossy(path);
    let corrupted = |what: &str| format!("phar error: \"{shown}\" is a corrupted tar file {what}");
    let truncated = || corrupted("(truncated)");
    let Some(first) = raw.get(..512) else {
        return Err(format!(
            "phar error: \"{shown}\" is not a tar file or is truncated"
        ));
    };
    let mut old = &first[257..262] != b"ustar";
    let mut signature = None;
    let mut out: Vec<Entry> = Vec::new();
    // the entries by name: a later one takes an earlier one's place
    let mut index: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut has_alias = false;
    let mut long_name: Option<Vec<u8>> = None;
    let mut pos = 0usize;
    // (a file that ends without the closing blocks is taken too)
    while pos != raw.len() || long_name.is_some() {
        let h = raw.get(pos..pos + 512).ok_or_else(truncated)?;
        let stored = octal(&h[CHECKSUM]);
        if stored == 0 && h.iter().all(|&b| b == 0) {
            break;
        }
        let mut sum = checksum(h, if old { 257 } else { 512 });
        if old && sum != stored && checksum(h, 512) == stored {
            // ustar without its marker
            sum = stored;
            old = false;
        }
        let size = entry_size(&h[124..136]).ok_or_else(|| corrupted("(invalid entry size)"))?;
        let typeflag = h[156];
        if typeflag == b'K' {
            return Err(format!(
                "phar error: \"{shown}\" is a tar file with an unsupported GNU long link entry"
            ));
        }
        let body_start = pos + 512;
        let next = body_start + size.div_ceil(512) * 512;
        if !old && matches!(typeflag, b'g' | b'x') {
            // pax headers
            if next > raw.len() {
                return Err(truncated());
            }
            pos = next;
            continue;
        }
        if cstr(&h[..100]) == b".phar/signature.bin" && (old || h[345] == 0) {
            signature = Some(read_signature(src, raw, pos, size, typeflag, path)?);
            break;
        }
        if long_name.is_none() && typeflag == b'L' {
            if size == 0 || size > raw.len() {
                return Err(corrupted("(invalid entry size)"));
            }
            if next > raw.len() {
                return Err(truncated());
            }
            long_name = Some(cstr(&raw[body_start..body_start + size]).to_vec());
            pos = next;
            continue;
        }
        let name = match long_name.take() {
            Some(n) => n,
            None => {
                let prefix = if old { b"" } else { cstr(&h[345..500]) };
                let mut name = cstr(&h[..100]).to_vec();
                if !prefix.is_empty() {
                    name = [prefix, b"/", &name].concat();
                }
                // some tar programs store directories with a trailing slash
                if name.last() == Some(&b'/') {
                    name.pop();
                }
                name
            }
        };
        if stored != sum {
            return Err(corrupted(&format!(
                "(checksum mismatch of file \"{}\")",
                String::from_utf8_lossy(&name)
            )));
        }
        let mode = octal(&h[100..108]);
        let kind = match typeflag {
            0 if old && mode & 0o170000 == 0o040000 => b'5',
            0 => b'0',
            t => t,
        };
        let link = match kind {
            b'1' | b'2' => cstr(&h[157..257]).to_vec(),
            _ => Vec::new(),
        };
        if kind == b'1' && !index.contains_key(&link) {
            return Err(corrupted(&format!(
                "- hard link to non-existent file \"{}\"",
                String::from_utf8_lossy(&link)
            )));
        }
        // phar_tar_type_has_data (the entry of a type without data has its
        // size, and what follows the header for its own content)
        let has_data = !matches!(typeflag, b'1'..=b'6');
        let body = raw.get(body_start..body_start + size);
        // phar_tar_process_metadata: nothing has its metadata twice
        let twice = name == b".phar/.metadata.bin"
            && index
                .get(&name)
                .is_some_and(|&i: &usize| !out[i].content.is_empty());
        if name.starts_with(b".phar/.metadata") && (body.is_none() || twice) {
            return Err(format!(
                "phar error: tar-based phar \"{shown}\" has invalid metadata in magic file \"{}\"",
                String::from_utf8_lossy(&name)
            ));
        }
        if name == b".phar/alias.txt" && !has_alias {
            check_alias(body, size, &shown)?;
            has_alias = true;
        }
        let content = if has_data {
            if next > raw.len() {
                return Err(truncated());
            }
            pos = next;
            body.unwrap_or_default().to_vec()
        } else {
            pos = body_start;
            match typeflag {
                b'5' => Vec::new(),
                _ => {
                    let end = body_start.saturating_add(size).min(raw.len());
                    raw[body_start..end].to_vec()
                }
            }
        };
        let entry = Entry {
            name,
            content,
            mtime: i64::from(octal(&h[136..148])),
            mode: mode & 0o777,
            kind,
            link,
            offset: body_start,
        };
        match index.get(&entry.name) {
            Some(&i) => out[i] = entry,
            None => {
                index.insert(entry.name.clone(), out.len());
                out.push(entry);
            }
        }
    }
    let has_stub = index.contains_key(&b".phar/stub.php"[..]);
    if signature.is_none() && has_stub && super::require_hash() {
        return Err(format!(
            "tar-based phar \"{shown}\" does not have a signature"
        ));
    }
    Ok(Tar {
        entries: out,
        signature,
        has_stub,
    })
}

impl Tar {
    /// phar_get_link_source: the entry `e` leads to.
    fn target<'a>(&'a self, mut e: &'a Entry) -> Option<&'a Entry> {
        let find = |name: &[u8]| self.entries.iter().find(|e| e.name == name);
        for _ in 0..=self.entries.len() {
            if e.link.is_empty() {
                return Some(e);
            }
            // phar_get_link_location
            let at = match (
                e.link.strip_prefix(b"/"),
                e.name.iter().rposition(|&b| b == b'/'),
            ) {
                (Some(link), _) => link.to_vec(),
                (None, Some(dir)) => [&e.name[..=dir], &e.link].concat(),
                (None, None) => e.link.clone(),
            };
            e = find(&e.link).or_else(|| find(&at))?;
        }
        None
    }

    /// The archive `phar://` reads: `src` is the tar this was read from.
    pub fn into_archive(self, src: Source, path: &[u8], compression: u32) -> PharArchive {
        let mut entries = HashMap::new();
        let mut dirs = HashMap::new();
        let names = self.entries.iter().map(|e| e.name.clone()).collect();
        // phar_tar_process_metadata
        let content = |name: &[u8]| {
            let e = self.entries.iter().find(|e| e.name == name);
            e.map(|e| e.content.clone()).unwrap_or_default()
        };
        let mut metadata: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
        for e in &self.entries {
            let of = e.name.strip_prefix(b".phar/.metadata/");
            if let Some(of) = of.and_then(|n| n.strip_suffix(b"/.metadata.bin")) {
                metadata.insert(of.to_vec(), e.content.clone());
            }
        }
        for e in &self.entries {
            let (flags, timestamp) = (e.mode, e.mtime as u32);
            if e.kind == b'5' {
                dirs.insert(e.name.clone(), (flags, timestamp));
                continue;
            }
            // (a link to nothing does not open)
            let (offset, csize) = self
                .target(e)
                .map_or((usize::MAX, usize::MAX), |t| (t.offset, t.content.len()));
            let entry = super::Entry {
                offset,
                csize,
                usize_: e.content.len(),
                flags,
                timestamp,
                crc32: 0,
                meta: metadata.remove(&e.name).unwrap_or_default(),
                header: None,
            };
            entries.insert(e.name.clone(), entry);
        }
        PharArchive {
            src,
            alias: content(b".phar/alias.txt"),
            path: path.to_vec(),
            entries,
            dirs,
            dir_meta: metadata,
            names,
            count: self.entries.len(),
            version: 0x1110,
            signature: self.signature,
            compression,
            meta: content(b".phar/.metadata.bin"),
            halt_offset: 0,
            tar: Some(self.has_stub),
            zip: false,
        }
    }
}

const NOT_DATA: &str = "PharData class can only be used for non-executable tar and zip archives";

/// phar_validate_alias
pub fn alias_ok(alias: &[u8]) -> bool {
    !alias
        .iter()
        .any(|c| matches!(c, b'/' | b'\\' | b':' | b';' | b'\n' | b'\r'))
}

/// `.phar/alias.txt`: its size and phar_validate_alias.
fn check_alias(body: Option<&[u8]>, size: usize, shown: &str) -> Result<(), String> {
    if size > 511 {
        return Err(format!(
            "phar error: tar-based phar \"{shown}\" has alias that is larger than 511 bytes, cannot process"
        ));
    }
    let Some(alias) = body else {
        return Err(format!(
            "phar error: Unable to read alias from tar-based phar \"{shown}\""
        ));
    };
    if !alias_ok(alias) {
        let alias = if size > 50 {
            [&alias[..50], b"..."].concat()
        } else {
            alias.to_vec()
        };
        return Err(format!(
            "phar error: invalid alias \"{}\" in tar-based phar \"{shown}\"",
            String::from_utf8_lossy(cstr(&alias))
        ));
    }
    Ok(())
}

/// The signature in the entry whose header is at `pos`: it signs everything
/// before that header, and is the last entry.
fn read_signature(
    src: &Source,
    raw: &[u8],
    pos: usize,
    size: usize,
    typeflag: u8,
    path: &[u8],
) -> Result<(u32, Vec<u8>), String> {
    let name = String::from_utf8_lossy(path);
    if size > 511 {
        return Err(format!(
            "phar error: tar-based phar \"{name}\" has signature that is larger than 511 bytes, cannot process"
        ));
    }
    let body = pos + 512;
    let Some(sig) = raw.get(body..body + size).filter(|s| s.len() > 8) else {
        return Err(format!(
            "phar error: tar-based phar \"{name}\" signature cannot be read"
        ));
    };
    let kind = u32::from_le_bytes([sig[0], sig[1], sig[2], sig[3]]);
    let hash = check_signature(src, pos, kind, &sig[8..], path).map_err(|why| {
        format!("phar error: tar-based phar \"{name}\" signature cannot be verified: {why}")
    })?;
    // (php skips the block after it too, the first of the closing two)
    let next = body
        + if matches!(typeflag, 0 | b'0') {
            1024
        } else {
            512
        };
    match raw.get(next..next + 512) {
        None => Err(format!(
            "phar error: \"{name}\" is a corrupted tar file (truncated)"
        )),
        Some(h) if h.iter().any(|&b| b != 0) => Err(format!(
            "phar error: \"{name}\" has entries after signature, invalid phar"
        )),
        Some(_) => Ok((kind, hash)),
    }
}

fn put_octal(field: &mut [u8], val: u64, digits: usize) {
    let mut v = val;
    for i in (0..digits).rev() {
        field[i] = b'0' + (v & 7) as u8;
        v >>= 3;
    }
}

/// Append the entries the way phar_tar_flush does. `Err` names an entry
/// whose path is too long for the tar format.
fn write(out: &mut Vec<u8>, entries: &mut [Entry]) -> Result<(), String> {
    for e in entries {
        let mut h = [0u8; 512];
        let name = &e.name;
        if name.len() > 100 {
            if name.len() > 256 {
                return Err(String::from_utf8_lossy(name).into_owned());
            }
            let mut b = name.len() - 101;
            while b < name.len() && name[b] != b'/' {
                b += 1;
            }
            if b >= name.len() || b > 155 {
                return Err(String::from_utf8_lossy(name).into_owned());
            }
            h[345..345 + b].copy_from_slice(&name[..b]);
            h[..name.len() - b - 1].copy_from_slice(&name[b + 1..]);
        } else {
            h[..name.len()].copy_from_slice(name);
        }
        put_octal(&mut h[100..108], e.mode as u64, 7);
        let size = e.content.len();
        put_octal(&mut h[124..136], size as u64, 11);
        put_octal(&mut h[136..148], e.mtime.max(0) as u64, 11);
        h[156] = e.kind;
        let link = &e.link[..e.link.len().min(100)];
        h[157..157 + link.len()].copy_from_slice(link);
        h[257..262].copy_from_slice(b"ustar");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u64 = h.iter().map(|&b| b as u64).sum();
        put_octal(&mut h[148..156], sum, 7);
        out.extend_from_slice(&h);
        e.offset = out.len();
        if size > 0 {
            out.extend_from_slice(&e.content);
            out.resize(out.len() + (size.div_ceil(512) * 512 - size), 0);
        }
    }
    Ok(())
}

/// phar_create_signature: `data` back, and its signature of type `kind`,
/// an openssl one with the private key `key`; or why there is none.
pub fn signature(
    data: Vec<u8>,
    kind: u32,
    key: Option<&[u8]>,
    path: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let shown = String::from_utf8_lossy(path);
    let digest = match kind {
        0x0010 => "sha1",
        0x0011 => "sha256",
        0x0012 => "sha512",
        _ => {
            let src = Source::Mem(data);
            let hash = hash_prefix(&src, src.len(), kind).unwrap_or_default();
            let Source::Mem(data) = src else {
                unreachable!("made above");
            };
            return Ok((data, hash));
        }
    };
    let key = key.ok_or_else(|| {
        format!("unable to write to phar \"{shown}\" with requested openssl signature")
    })?;
    match crate::ext::openssl::sign_with_pem(key, digest, &data) {
        Ok(hash) => Ok((data, hash)),
        Err(true) => Err(format!(
            "unable to write phar \"{shown}\" with requested openssl signature"
        )),
        Err(false) => Err("unable to process private key".to_string()),
    }
}

/// The archive signed as `kind` says.
fn sign(
    tar: Vec<u8>,
    kind: u32,
    key: Option<&[u8]>,
    path: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let (mut tar, hash) = signature(tar, kind, key, path)
        .map_err(|why| format!("phar error: unable to write signature to tar-based phar: {why}"))?;
    let len = hash.len() as u32;
    let entry = Entry {
        name: b".phar/signature.bin".to_vec(),
        kind: b'0',
        link: Vec::new(),
        offset: 0,
        content: [&kind.to_le_bytes()[..], &len.to_le_bytes(), &hash].concat(),
        mtime: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64),
        mode: 0o666,
    };
    write(&mut tar, &mut [entry])?;
    Ok((tar, hash))
}

/// `[type, getSignature()'s array]`
fn signature_value(kind: u32, hash: &[u8]) -> Value {
    let mut a = PhpArray::new();
    a.insert(
        ArrayKey::from_bytes(b"hash"),
        Value::str(signature_hex(hash)),
    );
    a.insert(
        ArrayKey::from_bytes(b"hash_type"),
        Value::str(signature_name(kind)),
    );
    let mut r = PhpArray::new();
    r.push(Value::Int(kind.into()));
    r.push(Value::Array(a));
    Value::Array(r)
}

/// Compress a finished tar for `Phar::GZ` / `Phar::BZ2`.
fn compress(tar: &[u8], comp: i64) -> Option<Vec<u8>> {
    match comp {
        GZ => Some(crate::ext::zlib::zraw::deflate(tar, -1, 31, 9, false).unwrap_or_default()),
        BZ2 => Some(crate::ext::bz2::compress(tar, 9, 0)),
        _ => None,
    }
}

fn entries_to_value(entries: Vec<Entry>) -> Value {
    let mut list = PhpArray::new();
    for e in entries {
        let mut a = PhpArray::new();
        let mut put = |k: &[u8], v: Value| a.insert(ArrayKey::from_bytes(k), v);
        put(b"name", Value::str(e.name));
        put(b"dir", Value::Bool(e.kind == b'5'));
        put(b"content", Value::str(e.content));
        put(b"mtime", Value::Int(e.mtime));
        put(b"mode", Value::Int(i64::from(e.mode)));
        if e.kind != b'0' {
            put(b"type", Value::str([e.kind]));
        }
        if !e.link.is_empty() {
            put(b"link", Value::str(e.link));
        }
        list.push(Value::Array(a));
    }
    Value::Array(list)
}

fn arg_bytes(args: &[Value], i: usize) -> Vec<u8> {
    rhp_values::conv::to_string_bytes(&super::deref(args.get(i).unwrap_or(&Value::Null)))
}

/// What PharData reads of an archive.
enum Data {
    /// With its compression as a whole.
    Tar(i64, Tar),
    Zip(Box<PharArchive>),
}

/// The archive in the file `path`; none when the file does not open, or
/// php's error.
fn open(path: &[u8]) -> Result<Option<Data>, String> {
    // (an executable archive becomes a data one when its name says tar or zip)
    let by_name = super::named_like(path, b"zip") || super::named_like(path, b"tar");
    let Some(src) = Source::open(path) else {
        return Ok(None);
    };
    let (src, comp) = super::unpack(src, path, true)?;
    let raw = src.read_at(0, src.len()).unwrap_or_default();
    if raw.starts_with(b"PK\x03\x04") {
        drop(raw);
        let zip = super::zip::read(src, path, true)?;
        return match zip.tar {
            Some(true) if !by_name => Err(NOT_DATA.to_string()),
            _ => Ok(Some(Data::Zip(Box::new(zip)))),
        };
    }
    if is_tar(&raw, path) {
        let tar = read(&src, &raw, path)?;
        if tar.has_stub && !by_name {
            return Err(NOT_DATA.to_string());
        }
        return Ok(Some(Data::Tar(i64::from(comp), tar)));
    }
    drop(raw);
    PharArchive::parse(src, path, false)?;
    let shown = String::from_utf8_lossy(path);
    Err(if super::named_like(path, b"zip") {
        format!("phar zip error: phar \"{shown}\" already exists as a regular phar and must be deleted from disk prior to creating as a zip-based phar")
    } else if super::named_like(path, b"tar") {
        format!("phar tar error: \"{shown}\" already exists as a regular phar and must be deleted from disk prior to creating as a tar-based phar")
    } else {
        NOT_DATA.to_string()
    })
}

/// The entries of an archive for the prelude: like a tar's (see
/// [`fn_open`]), and 'comp' and 'raw' of a compressed one, 'crc', 'meta'
/// for metadata, 'unread' for one whose crc32 is not checked and 'err' for
/// one that cannot be read.
pub(super) fn archive_entries(arc: &PharArchive) -> Value {
    let mut list = PhpArray::new();
    for name in &arc.names {
        let mut a = PhpArray::new();
        let mut put = |k: &[u8], v: Value| a.insert(ArrayKey::from_bytes(k), v);
        put(b"name", Value::str(name.clone()));
        let meta = if let Some((flags, time)) = arc.dirs.get(name) {
            put(b"dir", Value::Bool(true));
            put(b"content", Value::str(""));
            put(b"mtime", Value::Int(i64::from(*time)));
            put(b"mode", Value::Int(i64::from(flags & 0o777)));
            arc.dir_meta.get(name)
        } else if let Some(e) = arc.entries.get(name) {
            put(b"dir", Value::Bool(false));
            let (content, err) = match arc.open(name, false) {
                Ok(content) => (content, None),
                Err(why) => (Vec::new(), Some(why)),
            };
            put(b"content", Value::str(content));
            put(b"mtime", Value::Int(i64::from(e.timestamp)));
            put(b"mode", Value::Int(i64::from(e.flags & 0o777)));
            put(b"crc", Value::Int(i64::from(e.crc32)));
            let comp = e.flags & (super::COMPRESSED_GZ | super::COMPRESSED_BZ2);
            if comp != 0 {
                let raw = arc.src.read_at(e.offset, e.csize).unwrap_or_default();
                put(b"comp", Value::Int(i64::from(comp)));
                put(b"raw", Value::str(raw.into_owned()));
            }
            if arc.zip {
                put(b"unread", Value::Bool(true));
            }
            if let Some(why) = err {
                let raw = arc.src.read_at(e.offset, e.csize).unwrap_or_default();
                put(b"err", Value::str(why));
                put(b"raw", Value::str(raw.into_owned()));
                put(b"size", Value::Int(e.usize_ as i64));
            }
            Some(&e.meta)
        } else {
            continue;
        };
        if let Some(meta) = meta.filter(|m| !m.is_empty()) {
            put(b"meta", Value::str(meta.clone()));
        }
        list.push(Value::Array(a));
    }
    Value::Array(list)
}

/// `__phar_entries(string $file): array`: the entries of an open archive.
pub fn fn_entries(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    let arc = super::with_phar_wrapper(host, |pw| Ok(pw.archives.borrow().get(&path).cloned()))?;
    Ok(arc.map_or(Value::Null, |arc| archive_entries(&arc)))
}

/// `__phar_content(string $file, string $name): string|array`: the contents
/// of an entry of an open archive, or in an array why there are none.
pub fn fn_content(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    let arc = super::with_phar_wrapper(host, |pw| Ok(pw.archives.borrow().get(&path).cloned()))?;
    let read = arc.map_or(Ok(Vec::new()), |arc| arc.open(&arg_bytes(args, 1), false));
    Ok(read.map_or_else(
        |why| {
            let mut a = PhpArray::new();
            a.push(Value::str(why));
            Value::Array(a)
        },
        Value::str,
    ))
}

/// `__phar_load(string $file): string|array`: the path of the archive in
/// `$file`, which is opened, or in an array why it is none (null: for no
/// reason).
pub fn fn_load(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = arg_bytes(args, 0);
    let opened = super::open_existing(host, &fname, None);
    crate::flush_stream_diags(host, "Phar::unlinkArchive")?;
    let why = match opened {
        Ok(Some(arc)) => return Ok(Value::str(arc.path.clone())),
        Ok(None) => format!(
            "unable to open phar for reading \"{}\"",
            String::from_utf8_lossy(&fname)
        ),
        Err(e) => e,
    };
    let mut a = PhpArray::new();
    a.push(Value::str(why));
    Ok(Value::Array(a))
}

/// `__phar_forget(string $file)`: the archive is not open any more.
pub fn fn_forget(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    super::with_phar_wrapper(host, |pw| {
        pw.archives.borrow_mut().retain(|_, a| a.path != path);
        Ok(())
    })?;
    Ok(Value::Null)
}

/// `__phar_pack(string $content, int $comp): string`: an entry's contents
/// compressed as `Phar::GZ` or `Phar::BZ2` say.
pub fn fn_pack(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let data = arg_bytes(args, 0);
    Ok(Value::str(if arg_int(args, 1) == GZ {
        crate::ext::zlib::zraw::deflate(&data, -1, -15, 9, false).unwrap_or_default()
    } else {
        crate::ext::bz2::compress(&data, 9, 0)
    }))
}

/// `__phardata_open(string $file, array $open): array|string` —
/// PharData::__construct's error, or for a file that is a key of `$open`
/// `['file' => string, 'entry' => string, 'open' => true]`, else `['file' => string, 'entry' => string]`, and for a file that
/// exists `'comp' => int, 'entries' => [['name','dir','content','mtime',
/// 'mode','type'?,'link'?], …], 'signature' => signature_value() or null`,
/// for a zip archive also `'meta' => string`.
pub fn fn_open(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const CTOR: &str = "PharData::__construct";
    let fname = crate::ext::standard::file::path_param(args, 0, CTOR, "filename")?;
    let (fname, entry, found) = super::with_phar_wrapper(host, |pw| Ok(pw.recognise(fname, 0)))?;
    crate::flush_stream_diags(host, CTOR)?;
    if !matches!(found, Detected::Archive(_)) {
        return Ok(Value::str(super::not_recognised(&fname, &found)));
    }
    if !crate::main::fopen_wrappers::check(host, CTOR, &fname, true)? {
        return Ok(Value::str("Phar creation or opening failed"));
    }
    let path = crate::zend::virtual_cwd::expand_filepath(&fname);
    // MAXPATHLEN
    if fname.len() >= 1024 || path.len() >= 1024 {
        return Ok(Value::str("Phar creation or opening failed"));
    }
    let known = match super::deref(&args[1]) {
        Value::Array(open) => open.get(&ArrayKey::from_bytes(&path)).is_some(),
        _ => false,
    };
    let executable = super::with_phar_wrapper(host, |pw| {
        let archives = pw.archives.borrow();
        Ok(archives.get(&path).is_some_and(|a| a.tar != Some(false)))
    })?;
    if executable && !known {
        return Ok(Value::str(NOT_DATA));
    }
    let tar = if known {
        None
    } else {
        let tar = open(&path);
        crate::flush_stream_diags(host, CTOR)?;
        match tar {
            Err(e) => return Ok(Value::str(e)),
            Ok(t) => t,
        }
    };
    super::with_phar_wrapper(host, |pw| {
        pw.note_writable(&path);
        Ok(())
    })?;
    let mut r = PhpArray::new();
    if known {
        r.insert(ArrayKey::from_bytes(b"open"), Value::Bool(true));
    }
    let mut put = |k: &[u8], v: Value| r.insert(ArrayKey::from_bytes(k), v);
    put(b"file", Value::str(path));
    put(b"entry", Value::str(entry.get(1..).unwrap_or_default()));
    let signature = |s: Option<(u32, Vec<u8>)>| {
        s.map_or(Value::Null, |(kind, hash)| signature_value(kind, &hash))
    };
    match tar {
        Some(Data::Tar(comp, tar)) => {
            put(b"comp", Value::Int(comp));
            put(b"signature", signature(tar.signature));
            put(b"entries", entries_to_value(tar.entries));
        }
        Some(Data::Zip(mut zip)) => {
            put(b"comp", Value::Int(0));
            put(b"signature", signature(zip.signature.take()));
            put(b"meta", Value::str(std::mem::take(&mut zip.meta)));
            if !zip.alias.is_empty() {
                put(b"alias", Value::str(zip.alias.clone()));
            }
            put(b"entries", archive_entries(&zip));
        }
        None => {}
    }
    Ok(Value::Array(r))
}

/// The file `path` (or what a wrapper makes of it) with `data` in it, for
/// `method`; false after the warning that says why it does not open.
fn put_file(host: &mut dyn Host, method: &str, path: &[u8], data: &[u8]) -> Result<bool, Thrown> {
    if !crate::main::fopen_wrappers::check_open(host, method, path)? {
        return Ok(false);
    }
    let Err(e) = crate::zend::virtual_cwd::write_file(path, data) else {
        return Ok(true);
    };
    // (php's open reports ENOTDIR as ENOENT)
    let errno = match e.raw_os_error() {
        Some(libc::ENOTDIR) => libc::ENOENT,
        e => e.unwrap_or(0),
    };
    let why = crate::main::streams::strerror(errno);
    let e = StreamError::warning(
        Code::OpenFailed,
        "plainfile",
        format!("Failed to open stream: {why}"),
    );
    stream_errors::add(host, method, e)?;
    Ok(false)
}

/// `__phardata_extract(string $file, string $content, int $mode,
/// string $method): ?bool` — null if the mode cannot be set.
pub fn fn_extract(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = String::from_utf8_lossy(&arg_bytes(args, 3)).into_owned();
    let path = arg_bytes(args, 0);
    if !put_file(host, &method, &path, &arg_bytes(args, 1))? {
        return Ok(Value::Bool(false));
    }
    let mode = arg_int(args, 2) as u32;
    let path = crate::zend::virtual_cwd::c_path(&path);
    let set = path.is_some_and(|p| unsafe { libc::chmod(p.as_ptr(), mode as libc::mode_t) } == 0);
    Ok(if set { Value::Bool(true) } else { Value::Null })
}

/// `__phardata_mkdir(string $dir, int $mode, string $method): ?bool` —
/// makes `$dir` unless it is there; null if it is a file.
pub fn fn_mkdir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    use crate::zend::virtual_cwd;
    let method = String::from_utf8_lossy(&arg_bytes(args, 2)).into_owned();
    let path = arg_bytes(args, 0);
    if crate::main::fopen_wrappers::check(host, &method, &path, true)? {
        if let Some(st) = crate::main::streams::sys_stat(&path, false) {
            return Ok(match st.is_dir {
                true => Value::Bool(true),
                false => Value::Null,
            });
        }
    }
    let full = virtual_cwd::expand_path(&path);
    let made = crate::main::fopen_wrappers::check(host, &method, &full, true)?
        && virtual_cwd::mkdir_all(&full, arg_int(args, 1) as u32).is_ok();
    Ok(Value::Bool(made))
}

fn arg_int(args: &[Value], i: usize) -> i64 {
    args.get(i)
        .map(|v| rhp_values::conv::to_int(&super::deref(v)))
        .unwrap_or(0)
}

/// `__phardata_save(string $file, array $entries, int $comp, int $sig,
/// string $method, ?string $key, ?string $zip): string|array|null` — the
/// error text, or the signature of type `$sig` (0 for none) that was
/// written, as signature_value(). `$zip` is the metadata of a zip archive,
/// null for a tar.
pub fn fn_save(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    if !matches!(super::deref(&args[6]), Value::Null) {
        return save_zip(host, args, &path);
    }
    let comp = arg_int(args, 2);
    let mut entries = Vec::new();
    if let Value::Array(list) = super::deref(args.get(1).unwrap_or(&Value::Null)) {
        for e in list.values() {
            let Value::Array(e) = super::deref(e) else {
                continue;
            };
            let get = |k: &[u8]| {
                e.get(&ArrayKey::from_bytes(k))
                    .map(super::deref)
                    .unwrap_or(Value::Null)
            };
            entries.push(Entry {
                name: rhp_values::conv::to_string_bytes(&get(b"name")),
                kind: match rhp_values::conv::to_string_bytes(&get(b"type"))[..] {
                    [kind] => kind,
                    _ if rhp_values::conv::to_bool(&get(b"dir")) => b'5',
                    _ => b'0',
                },
                link: rhp_values::conv::to_string_bytes(&get(b"link")),
                offset: 0,
                content: rhp_values::conv::to_string_bytes(&get(b"content")),
                mtime: rhp_values::conv::to_int(&get(b"mtime")),
                mode: rhp_values::conv::to_int(&get(b"mode")) as u32,
            });
        }
    }
    let kind = rhp_values::conv::to_int(&super::deref(&args[3])) as u32;
    let mut tar = Vec::new();
    if let Err(name) = write(&mut tar, &mut entries) {
        return Ok(Value::str(format!(
            "tar-based phar \"{}\" cannot be created, filename \"{name}\" is too long for tar file format",
            String::from_utf8_lossy(&path)
        )));
    }
    let mut signature = Value::Null;
    let mut signed_as = None;
    if kind != 0 {
        let key = match super::deref(&args[5]) {
            Value::Null => None,
            v => Some(rhp_values::conv::to_string_bytes(&v)),
        };
        match sign(tar, kind, key.as_deref(), &path) {
            Ok((signed, hash)) => {
                tar = signed;
                signature = signature_value(kind, &hash);
                signed_as = Some((kind, hash));
            }
            Err(e) => return Ok(Value::str(e)),
        }
    }
    tar.resize(tar.len() + 1024, 0);
    let packed = compress(&tar, comp);
    let data = packed.as_deref().unwrap_or(&tar);
    let name = String::from_utf8_lossy(&arg_bytes(args, 4)).into_owned();
    if put_file(host, &name, &path, data)? {
        // `phar://` reads the archive as it is open here
        let src = match packed {
            None => Source::open(&path),
            Some(_) => None,
        };
        let arc = Tar {
            entries,
            signature: signed_as,
            has_stub: false,
        }
        .into_archive(src.unwrap_or(Source::Mem(tar)), &path, comp as u32);
        reopen(host, &path, arc)?;
        return Ok(signature);
    }
    Ok(cannot_write(&path))
}

fn cannot_write(path: &[u8]) -> Value {
    Value::str(format!(
        "unable to open new phar \"{}\" for writing",
        String::from_utf8_lossy(path)
    ))
}

/// `phar://` reads the archive that was written, `arc`.
fn reopen(host: &mut dyn Host, path: &[u8], arc: PharArchive) -> Result<(), Thrown> {
    super::with_phar_wrapper(host, |pw| {
        pw.archives.borrow_mut().retain(|_, a| a.path != path);
        pw.install(path, None, Rc::new(arc));
        pw.note_writable(path);
        Ok(())
    })
}

/// [`fn_save`] for a zip archive.
fn save_zip(host: &mut dyn Host, args: &[Value], path: &[u8]) -> Result<Value, Thrown> {
    use rhp_values::conv::{to_bool, to_int, to_string_bytes};
    let mut entries = Vec::new();
    if let Value::Array(list) = super::deref(&args[1]) {
        for e in list.values() {
            let Value::Array(e) = super::deref(e) else {
                continue;
            };
            let get = |k: &[u8]| {
                e.get(&ArrayKey::from_bytes(k))
                    .map(super::deref)
                    .unwrap_or(Value::Null)
            };
            let content = to_string_bytes(&get(b"content"));
            let comp = to_int(&get(b"comp")) as u32;
            // (what cannot be read stays as it is)
            let broken = !matches!(get(b"err"), Value::Null);
            entries.push(super::zip::NewEntry {
                name: to_string_bytes(&get(b"name")),
                dir: to_bool(&get(b"dir")),
                flags: comp | (to_int(&get(b"mode")) as u32 & 0o777),
                size: match broken {
                    true => to_int(&get(b"size")) as usize,
                    false => content.len(),
                },
                crc32: match broken {
                    true => to_int(&get(b"crc")) as u32,
                    false => crate::ext::zlib::zraw::crc32(&content),
                },
                data: match comp {
                    0 if !broken => content,
                    _ => to_string_bytes(&get(b"raw")),
                },
                mtime: to_int(&get(b"mtime")),
                meta: to_string_bytes(&get(b"meta")),
            });
        }
    }
    let key = match super::deref(&args[5]) {
        Value::Null => None,
        v => Some(to_string_bytes(&v)),
    };
    let kind = arg_int(args, 3) as u32;
    let zip = super::zip::write(&entries, &arg_bytes(args, 6), kind, key.as_deref(), path);
    let zip = match zip {
        Ok(zip) => zip,
        Err(e) => return Ok(Value::str(e)),
    };
    let name = String::from_utf8_lossy(&arg_bytes(args, 4)).into_owned();
    if !put_file(host, &name, path, &zip)? {
        return Ok(cannot_write(path));
    }
    drop(entries);
    let src = Source::open(path).unwrap_or(Source::Mem(zip));
    let mut signature = Value::Null;
    if let Ok(arc) = super::zip::read(src, path, false) {
        if let Some((kind, hash)) = &arc.signature {
            signature = signature_value(*kind, hash);
        }
        reopen(host, path, arc)?;
    }
    Ok(signature)
}
