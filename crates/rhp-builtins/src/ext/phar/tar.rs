//! Tar-based `PharData` archives (php-src `ext/phar/tar.c`): reading a
//! (gzip / bzip2 compressed) tar's headers, and writing one with phar's own
//! header layout (`phar_tar_writeheaders_int`: ustar magic, mode /
//! size / mtime as 7/11/11 octal digits, uid/gid left empty, names over 100
//! bytes split into `prefix`), followed by the two zero blocks. Also what
//! `PharData` does natively for tar and zip archives alike.

use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;

use rhp_values::{ArrayKey, PhpArray, Value};

use super::source::{self, in_memory, open_entry, raw, shown, Check, Contents, Source, Spool};
use super::zip::{self, Body, NewEntry};
use super::{check_signature, hash_prefix, signature_hex, signature_name, Detected, PharArchive};
use crate::main::streams::stream_errors::{self, Code, StreamError};
use crate::{Host, Thrown};

/// One archive entry, in manifest order.
#[derive(Clone)]
pub struct Entry {
    pub name: Vec<u8>,
    pub mtime: i64,
    pub mode: u32,
    /// The header's type flag: `0` a file, `5` a directory, `1` and `2`
    /// links to the entry `link`.
    pub kind: u8,
    pub link: Vec<u8>,
    /// Where the content is in the tar, and its size.
    pub offset: usize,
    pub size: usize,
    /// The header's checksum (php's crc32 of the entry).
    pub sum: u32,
}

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

/// phar_parse_tarfile: the entries of the (decompressed) tar `src`, the
/// file `path`; or php's error.
pub fn read(src: &Source, path: &[u8]) -> Result<Tar, String> {
    let shown_path = shown(path);
    let corrupted =
        |what: &str| format!("phar error: \"{shown_path}\" is a corrupted tar file {what}");
    let truncated = || corrupted("(truncated)");
    let total = src.len();
    let Some(first) = src.read_at(0, 512) else {
        return Err(format!(
            "phar error: \"{shown_path}\" is not a tar file or is truncated"
        ));
    };
    let mut old = &first[257..262] != b"ustar";
    drop(first);
    let mut signature = None;
    let mut out: Vec<Entry> = Vec::new();
    // the entries by name: a later one takes an earlier one's place
    let mut index: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut has_alias = false;
    let mut long_name: Option<Vec<u8>> = None;
    let mut pos = 0usize;
    // (a file that ends without the closing blocks is taken too)
    while pos != total || long_name.is_some() {
        let h = src.read_at(pos, 512).ok_or_else(truncated)?;
        let stored = octal(&h[CHECKSUM]);
        if stored == 0 && h.iter().all(|&b| b == 0) {
            break;
        }
        let mut sum = checksum(&h, if old { 257 } else { 512 });
        if old && sum != stored && checksum(&h, 512) == stored {
            // ustar without its marker
            sum = stored;
            old = false;
        }
        let size = entry_size(&h[124..136]).ok_or_else(|| corrupted("(invalid entry size)"))?;
        let typeflag = h[156];
        if typeflag == b'K' {
            return Err(format!(
                "phar error: \"{shown_path}\" is a tar file with an unsupported GNU long link entry"
            ));
        }
        let body_start = pos + 512;
        let next = body_start + size.div_ceil(512) * 512;
        if !old && matches!(typeflag, b'g' | b'x') {
            // pax headers
            if next > total {
                return Err(truncated());
            }
            pos = next;
            continue;
        }
        if cstr(&h[..100]) == b".phar/signature.bin" && (old || h[345] == 0) {
            signature = Some(read_signature(src, pos, size, typeflag, path)?);
            break;
        }
        if long_name.is_none() && typeflag == b'L' {
            if size == 0 || size > total {
                return Err(corrupted("(invalid entry size)"));
            }
            if next > total {
                return Err(truncated());
            }
            let name = src.read_at(body_start, size).unwrap_or_default();
            long_name = Some(cstr(&name).to_vec());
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
                shown(&name)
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
                shown(&link)
            )));
        }
        // phar_tar_type_has_data (the entry of a type without data has its
        // size, and what follows the header for its own content)
        let has_data = !matches!(typeflag, b'1'..=b'6');
        let whole = size <= total - body_start;
        // phar_tar_process_metadata: nothing has its metadata twice
        let twice = name == b".phar/.metadata.bin"
            && index.get(&name).is_some_and(|&i: &usize| out[i].size != 0);
        if name.starts_with(b".phar/.metadata") && (!whole || twice) {
            return Err(format!(
                "phar error: tar-based phar \"{shown_path}\" has invalid metadata in magic file \"{}\"",
                shown(&name)
            ));
        }
        if name == b".phar/alias.txt" && !has_alias {
            // (one that is too long is not read)
            let body = src.read_at(body_start, size.min(512));
            check_alias(body.as_deref().filter(|_| whole), size, &shown_path)?;
            has_alias = true;
        }
        if has_data && next > total {
            return Err(truncated());
        }
        pos = if has_data { next } else { body_start };
        let entry = Entry {
            name,
            mtime: i64::from(octal(&h[136..148])),
            mode: mode & 0o777,
            kind,
            link,
            offset: body_start,
            size: match typeflag {
                b'5' => 0,
                _ => size.min(total - body_start),
            },
            sum: stored,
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
            "tar-based phar \"{shown_path}\" does not have a signature"
        ));
    }
    Ok(Tar {
        entries: out,
        signature,
        has_stub,
    })
}

impl Entry {
    fn read(&self, src: &Source) -> Vec<u8> {
        let content = src.read_at(self.offset, self.size);
        content.map(|c| c.into_owned()).unwrap_or_default()
    }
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
    pub fn into_archive(self, src: Rc<Source>, path: &[u8], compression: u32) -> PharArchive {
        let mut entries = HashMap::new();
        let mut dirs = HashMap::new();
        let names = self.entries.iter().map(|e| e.name.clone()).collect();
        // phar_tar_process_metadata
        let content = |name: &[u8]| {
            let e = self.entries.iter().find(|e| e.name == name);
            e.map(|e| e.read(&src)).unwrap_or_default()
        };
        let (alias, meta) = (content(b".phar/alias.txt"), content(b".phar/.metadata.bin"));
        let mut metadata: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
        for e in &self.entries {
            let of = e.name.strip_prefix(b".phar/.metadata/");
            if let Some(of) = of.and_then(|n| n.strip_suffix(b"/.metadata.bin")) {
                metadata.insert(of.to_vec(), e.read(&src));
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
                .map_or((usize::MAX, usize::MAX), |t| (t.offset, t.size));
            let entry = super::Entry {
                offset,
                csize,
                usize_: e.size,
                flags,
                timestamp,
                crc32: e.sum,
                meta: metadata.remove(&e.name).unwrap_or_default(),
                header: None,
            };
            entries.insert(e.name.clone(), entry);
        }
        PharArchive {
            src,
            alias,
            path: path.to_vec(),
            entries,
            dirs,
            dir_meta: metadata,
            names,
            ghosts: Vec::new(),
            count: self.entries.len(),
            version: 0x1110,
            signature: self.signature,
            compression,
            meta,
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
fn check_alias(body: Option<&[u8]>, size: usize, shown_path: &str) -> Result<(), String> {
    if size > 511 {
        return Err(format!(
            "phar error: tar-based phar \"{shown_path}\" has alias that is larger than 511 bytes, cannot process"
        ));
    }
    let Some(alias) = body else {
        return Err(format!(
            "phar error: Unable to read alias from tar-based phar \"{shown_path}\""
        ));
    };
    if !alias_ok(alias) {
        let alias = if size > 50 {
            [&alias[..50], b"..."].concat()
        } else {
            alias.to_vec()
        };
        return Err(format!(
            "phar error: invalid alias \"{}\" in tar-based phar \"{shown_path}\"",
            shown(cstr(&alias))
        ));
    }
    Ok(())
}

/// The signature in the entry whose header is at `pos`: it signs everything
/// before that header, and is the last entry.
fn read_signature(
    src: &Source,
    pos: usize,
    size: usize,
    typeflag: u8,
    path: &[u8],
) -> Result<(u32, Vec<u8>), String> {
    let name = shown(path);
    if size > 511 {
        return Err(format!(
            "phar error: tar-based phar \"{name}\" has signature that is larger than 511 bytes, cannot process"
        ));
    }
    let body = pos + 512;
    let Some(sig) = src.read_at(body, size).filter(|s| s.len() > 8) else {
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
    match src.read_at(next, 512) {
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

/// phar_tar_writeheaders_int: the entry `e` with its contents, behind
/// `out`. `Err` is php's text.
fn write(
    out: &mut Spool,
    e: &mut Entry,
    contents: Option<&Contents>,
    path: &[u8],
) -> Result<(), String> {
    let mut h = [0u8; 512];
    let name = &e.name;
    let refuse = |why: &str| {
        Err(format!(
            "tar-based phar \"{}\" cannot be created, {why}",
            shown(path)
        ))
    };
    if name.len() > 100 {
        let too_long = || {
            refuse(&format!(
                "filename \"{}\" is too long for tar file format",
                shown(name)
            ))
        };
        if name.len() > 256 {
            return too_long();
        }
        let mut b = name.len() - 101;
        while b < name.len() && name[b] != b'/' {
            b += 1;
        }
        if b >= name.len() || b > 155 {
            return too_long();
        }
        h[345..345 + b].copy_from_slice(&name[..b]);
        h[..name.len() - b - 1].copy_from_slice(&name[b + 1..]);
    } else {
        h[..name.len()].copy_from_slice(name);
    }
    if e.link.len() >= 100 {
        return refuse(&format!(
            "link \"{}\" is too long for format",
            shown(&e.link)
        ));
    }
    let size = contents.map_or(0, |c| c.len);
    put_octal(&mut h[100..108], e.mode as u64, 7);
    put_octal(&mut h[124..136], size as u64, 11);
    put_octal(&mut h[136..148], e.mtime.max(0) as u64, 11);
    h[156] = e.kind;
    h[157..157 + e.link.len()].copy_from_slice(&e.link);
    h[257..262].copy_from_slice(b"ustar");
    h[263..265].copy_from_slice(b"00");
    h[148..156].copy_from_slice(b"        ");
    e.sum = h.iter().map(|&b| u32::from(b)).sum();
    put_octal(&mut h[148..156], e.sum.into(), 7);
    let unwritten = |_| {
        format!(
            "tar-based phar \"{}\" cannot be created, contents of file \"{}\" could not be written",
            shown(path),
            shown(name)
        )
    };
    out.write_all(&h).map_err(unwritten)?;
    e.offset = out.len();
    e.size = size;
    if let Some(c) = contents.filter(|_| size > 0) {
        c.copy(out).map_err(unwritten)?;
        let pad = (e.offset + size.div_ceil(512) * 512).saturating_sub(out.len());
        out.write_all(&vec![0; pad]).map_err(unwritten)?;
    }
    Ok(())
}

/// phar_create_signature: the signature of type `kind` of `src`, an openssl
/// one with the private key `key`; or why there is none.
pub fn signature(
    src: &Source,
    kind: u32,
    key: Option<&[u8]>,
    path: &[u8],
) -> Result<Vec<u8>, String> {
    let shown_path = shown(path);
    let digest = match kind {
        0x0010 => "sha1",
        0x0011 => "sha256",
        0x0012 => "sha512",
        _ => return Ok(hash_prefix(src, src.len(), kind).unwrap_or_default()),
    };
    let key = key.ok_or_else(|| {
        format!("unable to write to phar \"{shown_path}\" with requested openssl signature")
    })?;
    let data = src.read_at(0, src.len()).unwrap_or_default();
    match crate::ext::openssl::sign_with_pem(key, digest, &data) {
        Ok(hash) => Ok(hash),
        Err(true) => Err(format!(
            "unable to write phar \"{shown_path}\" with requested openssl signature"
        )),
        Err(false) => Err("unable to process private key".to_string()),
    }
}

/// Signs the tar as `kind` says.
fn sign(tar: &mut Spool, kind: u32, key: Option<&[u8]>, path: &[u8]) -> Result<Vec<u8>, String> {
    let signed = tar
        .view()
        .map_err(|_| "unable to create temporary file".to_string())?;
    let hash = signature(&signed, kind, key, path)
        .map_err(|why| format!("phar error: unable to write signature to tar-based phar: {why}"))?;
    let len = hash.len() as u32;
    let mut entry = Entry {
        name: b".phar/signature.bin".to_vec(),
        kind: b'0',
        link: Vec::new(),
        offset: 0,
        size: 0,
        sum: 0,
        mtime: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64),
        mode: 0o666,
    };
    let content = [&kind.to_le_bytes()[..], &len.to_le_bytes(), &hash].concat();
    write(tar, &mut entry, Some(&in_memory(content)), path)?;
    Ok(hash)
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

/// The entries of a tar for the prelude: in an array 'name', 'dir',
/// 'mtime' and 'mode', the header's 'type' and 'link', if they are not a
/// file's, its 'sum', and where the contents are: 'at' in 'src', 'size'
/// long.
fn entries_to_value(entries: Vec<Entry>, src: i64) -> Value {
    let mut list = PhpArray::new();
    for e in entries {
        let mut a = PhpArray::new();
        let mut put = |k: &[u8], v: Value| a.insert(ArrayKey::from_bytes(k), v);
        put(b"name", Value::str(e.name));
        put(b"dir", Value::Bool(e.kind == b'5'));
        put(b"mtime", Value::Int(e.mtime));
        put(b"mode", Value::Int(i64::from(e.mode)));
        put(b"sum", Value::Int(i64::from(e.sum)));
        if e.kind != b'0' {
            put(b"type", Value::str([e.kind]));
        }
        if !e.link.is_empty() {
            put(b"link", Value::str(e.link));
        }
        place(&mut a, src, e.offset, e.size, e.size);
        list.push(Value::Array(a));
    }
    Value::Array(list)
}

/// Where the contents of an entry are.
fn place(a: &mut PhpArray, src: i64, offset: usize, csize: usize, size: usize) {
    for (k, n) in [
        (&b"src"[..], src),
        (b"at", offset as i64),
        (b"csize", csize as i64),
        (b"size", size as i64),
    ] {
        a.insert(ArrayKey::from_bytes(k), Value::Int(n));
    }
}

fn arg_bytes(args: &[Value], i: usize) -> Vec<u8> {
    rhp_values::conv::to_string_bytes(&super::deref(args.get(i).unwrap_or(&Value::Null)))
}

/// What PharData reads of an archive.
enum Data {
    /// With its compression as a whole.
    Tar(u32, Tar, Rc<Source>),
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
    let (src, comp) = source::unpack(src, path, true)?;
    let head = src.head();
    if head.starts_with(b"PK\x03\x04") {
        let zip = zip::read(src, path, true)?;
        return match zip.tar {
            Some(true) if !by_name => Err(NOT_DATA.to_string()),
            _ => Ok(Some(Data::Zip(Box::new(zip)))),
        };
    }
    if is_tar(&head, path) {
        let tar = read(&src, path)?;
        if tar.has_stub && !by_name {
            return Err(NOT_DATA.to_string());
        }
        return Ok(Some(Data::Tar(comp, tar, Rc::new(src))));
    }
    PharArchive::parse(src, path, false)?;
    let shown_path = shown(path);
    Err(if super::named_like(path, b"zip") {
        format!("phar zip error: phar \"{shown_path}\" already exists as a regular phar and must be deleted from disk prior to creating as a zip-based phar")
    } else if super::named_like(path, b"tar") {
        format!("phar tar error: \"{shown_path}\" already exists as a regular phar and must be deleted from disk prior to creating as a tar-based phar")
    } else {
        NOT_DATA.to_string()
    })
}

/// The entries of an archive for the prelude: like a tar's (see
/// [`entries_to_value`]), but with 'crc' for 'sum'; and the compression:
/// 'comp' that it is to have and 'pack' that it has, 'csize' long, 'head'
/// where the local header in a zip is, 'meta' for metadata, and 'unread'
/// for one whose crc32 is not checked.
fn archive_entries(arc: &PharArchive, src: i64) -> Value {
    let mut list = PhpArray::new();
    for name in &arc.names {
        let mut a = PhpArray::new();
        let mut put = |k: &[u8], v: Value| a.insert(ArrayKey::from_bytes(k), v);
        put(b"name", Value::str(name.clone()));
        let meta = if let Some((flags, time)) = arc.dirs.get(name) {
            put(b"dir", Value::Bool(true));
            put(b"mtime", Value::Int(i64::from(*time)));
            put(b"mode", Value::Int(i64::from(flags & 0o777)));
            place(&mut a, src, 0, 0, 0);
            arc.dir_meta.get(name)
        } else if let Some(e) = arc.entries.get(name) {
            put(b"dir", Value::Bool(false));
            put(b"mtime", Value::Int(i64::from(e.timestamp)));
            put(b"mode", Value::Int(i64::from(e.flags & 0o777)));
            if arc.zip {
                put(b"unread", Value::Bool(true));
            }
            put_packed(&mut a, src, e, arc.zip || arc.tar.is_none());
            Some(&e.meta)
        } else {
            continue;
        };
        if let Some(meta) = meta.filter(|m| !m.is_empty()) {
            a.insert(ArrayKey::from_bytes(b"meta"), Value::str(meta.clone()));
        }
        list.push(Value::Array(a));
    }
    Value::Array(list)
}

/// Where the contents of the entry `e` are in `src`, and how; with its crc32
/// if it has one (`summed`).
fn put_packed(a: &mut PhpArray, src: i64, e: &super::Entry, summed: bool) {
    let mut put = |k: &[u8], v: i64| a.insert(ArrayKey::from_bytes(k), Value::Int(v));
    if summed {
        put(b"crc", i64::from(e.crc32));
    }
    let comp = e.flags & (super::COMPRESSED_GZ | super::COMPRESSED_BZ2);
    if comp != 0 {
        put(b"comp", i64::from(comp));
        put(b"pack", i64::from(comp));
    }
    if let Some(header) = e.header {
        put(b"head", header as i64);
    }
    place(a, src, e.offset, e.csize, e.usize_);
}

/// An entry of the prelude's, as [`archive_entries`] and
/// [`entries_to_value`] make them; one with 'content' was not written yet.
struct Item(PhpArray);

impl Item {
    fn get(&self, k: &[u8]) -> Option<Value> {
        self.0.get(&ArrayKey::from_bytes(k)).map(super::deref)
    }

    fn int(&self, k: &[u8]) -> i64 {
        self.get(k).map_or(0, |v| rhp_values::conv::to_int(&v))
    }

    fn bytes(&self, k: &[u8]) -> Vec<u8> {
        self.get(k)
            .map(|v| rhp_values::conv::to_string_bytes(&v))
            .unwrap_or_default()
    }

    fn flag(&self, k: &[u8]) -> bool {
        self.get(k).is_some_and(|v| rhp_values::conv::to_bool(&v))
    }

    /// Where its bytes are, in the source 'src'.
    fn packed(&self) -> super::Entry {
        super::Entry {
            offset: self.int(b"at") as usize,
            csize: self.int(b"csize") as usize,
            usize_: self.int(b"size") as usize,
            flags: self.int(b"pack") as u32,
            timestamp: 0,
            crc32: self.int(b"crc") as u32,
            meta: Vec::new(),
            // (looked at once)
            header: self
                .get(b"head")
                .filter(|_| self.flag(b"unread"))
                .map(|v| rhp_values::conv::to_int(&v) as usize),
        }
    }

    /// phar_open_entry_fp: its contents, or what is wrong with them in the
    /// archive `path`.
    fn open(&self, src: Option<&Rc<Source>>, path: &[u8]) -> Result<Contents, String> {
        if let Some(content) = self.get(b"content") {
            return Ok(in_memory(rhp_values::conv::to_string_bytes(&content)));
        }
        let Some(src) = src else {
            return Ok(in_memory(Vec::new()));
        };
        let check = Check {
            crc: false,
            summed: self.get(b"crc").is_some(),
            notice: true,
        };
        let e = self.packed();
        // (php thinks that it has this one unpacked, and has not)
        if self.flag(b"tried") {
            return Ok(in_memory(Vec::new()));
        }
        if e.flags == 0 && e.header.is_none() {
            // (what a file that has shrunk still holds)
            return Ok(Contents::of(src, e.offset, e.stored()));
        }
        open_entry(src, path, &self.bytes(b"name"), &e, check)
    }
}

/// The source of `item`.
fn source_of(host: &dyn Host, item: &Item) -> Result<Option<Rc<Source>>, Thrown> {
    let id = item.int(b"src");
    super::with_phar_wrapper(host, |pw| Ok(pw.source(id)))
}

/// `[$why]`
fn why_value(why: String) -> Value {
    let mut a = PhpArray::new();
    a.push(Value::str(raw(&why)));
    Value::Array(a)
}

/// `__phar_entries(string $file): array`: the entries of an open archive.
pub fn fn_entries(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    super::with_phar_wrapper(host, |pw| {
        let arc = pw.archives.borrow().get(&path).cloned();
        Ok(arc.map_or(Value::Null, |arc| {
            archive_entries(&arc, pw.source_id(&arc.src))
        }))
    })
}

/// `__phar_content(string $file, string $name, string $method):
/// string|array`: the contents of an entry of an open archive, or in an
/// array why there are none.
pub fn fn_content(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    let arc = super::with_phar_wrapper(host, |pw| Ok(pw.archives.borrow().get(&path).cloned()))?;
    let Some(arc) = arc else {
        return Ok(Value::str(""));
    };
    let read = arc.contents(&arg_bytes(args, 1), false, true);
    crate::flush_stream_diags(host, &rhp_values::text::lossless(&arg_bytes(args, 2)))?;
    Ok(read.map_or_else(why_value, |c| Value::str(c.read())))
}

/// `__phardata_read(array $entry, string $file, string $method, bool
/// $check): string|array|null`: the contents of an entry of the archive
/// `$file`, or in an array why there are none; to `$check` only, null when
/// they are sound.
pub fn fn_read(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Value::Array(e) = super::deref(&args[0]) else {
        return Ok(Value::str(""));
    };
    let item = Item(e);
    let src = source_of(host, &item)?;
    let read = item.open(src.as_ref(), &arg_bytes(args, 1));
    crate::flush_stream_diags(host, &rhp_values::text::lossless(&arg_bytes(args, 2)))?;
    Ok(match read {
        Err(why) => why_value(why),
        Ok(_) if rhp_values::conv::to_bool(&super::deref(&args[3])) => Value::Null,
        Ok(c) => Value::str(c.read()),
    })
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
        Ok(None) => format!("unable to open phar for reading \"{}\"", shown(&fname)),
        Err(e) => e,
    };
    let mut a = PhpArray::new();
    a.push(Value::str(raw(&why)));
    Ok(Value::Array(a))
}

/// `__phar_forget(string $file)`: the archive is not open any more.
pub fn fn_forget(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    super::with_phar_wrapper(host, |pw| {
        pw.forget(&path);
        Ok(())
    })?;
    Ok(Value::Null)
}

/// `__phar_refs(string $file, int $more): int`: how many objects there are
/// of an archive (and `$more` from now on).
pub fn fn_refs(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    let more = arg_int(args, 1);
    super::with_phar_wrapper(host, |pw| {
        let mut refs = pw.refs.borrow_mut();
        let n = refs.get(&path).copied().unwrap_or(0) + more;
        if n > 0 {
            refs.insert(path, n);
        } else {
            refs.remove(&path);
        }
        Ok(Value::Int(n.max(0)))
    })
}

/// `__phardata_open(string $file, array $open, ?string $alias): array|string`
/// — PharData::__construct's error, or `['file' => string, 'entry' =>
/// string, 'closed' => [the archives that another one took the alias of]]`,
/// and for a file that exists and is no key of `$open` `'comp' => int, 'entries' => [entries_to_value() or
/// archive_entries()], 'signature' => signature_value() or null`, `'alias'
/// => string` if it has one, and for a zip archive `'meta' => string`.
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
    let alias = super::alias_arg(args.get(2));
    let closed = super::with_phar_wrapper(host, |pw| Ok(pw.closed.borrow().clone()))?;
    let known = match super::deref(&args[1]) {
        Value::Array(open) => {
            open.get(&ArrayKey::from_bytes(&path)).is_some() && !closed.contains(&path)
        }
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
            Err(e) => return Ok(Value::str(raw(&e))),
            Ok(t) => t,
        }
    };
    super::with_phar_wrapper(host, |pw| {
        pw.note_writable(&path);
        Ok(())
    })?;
    let mut r = PhpArray::new();
    let mut put = |k: &[u8], v: Value| r.insert(ArrayKey::from_bytes(k), v);
    put(b"file", Value::str(path.clone()));
    put(b"entry", Value::str(entry.get(1..).unwrap_or_default()));
    let signature = |s: Option<(u32, Vec<u8>)>| {
        s.map_or(Value::Null, |(kind, hash)| signature_value(kind, &hash))
    };
    let (mut arc, entries) = match tar {
        Some(Data::Tar(comp, tar, src)) => {
            put(b"comp", Value::Int(i64::from(comp)));
            put(b"signature", signature(tar.signature.clone()));
            let id = super::with_phar_wrapper(host, |pw| Ok(pw.source_id(&src)))?;
            let entries = tar.entries.clone();
            (
                tar.into_archive(src, &path, comp),
                entries_to_value(entries, id),
            )
        }
        Some(Data::Zip(zip)) => {
            put(b"comp", Value::Int(0));
            put(b"signature", signature(zip.signature.clone()));
            put(b"meta", Value::str(zip.meta.clone()));
            let id = super::with_phar_wrapper(host, |pw| Ok(pw.source_id(&zip.src)))?;
            let entries = archive_entries(&zip, id);
            (*zip, entries)
        }
        None => {
            put(b"closed", take_closed(host)?);
            return Ok(Value::Array(r));
        }
    };
    if !arc.alias.is_empty() {
        put(b"alias", Value::str(arc.alias.clone()));
    } else if let Some(alias) = &alias {
        put(b"alias", Value::str(alias.clone()));
    }
    put(b"entries", entries);
    arc.tar = Some(false);
    let own = arc.alias.is_empty();
    let installed = super::with_phar_wrapper(host, |pw| {
        if let Err(e) = pw.claim_alias(&arc, alias.as_deref()) {
            return Ok(Err(e));
        }
        pw.replace(arc, alias.as_deref().filter(|_| own));
        Ok(Ok(()))
    })?;
    if let Err(e) = installed {
        return Ok(Value::str(raw(&e)));
    }
    r.insert(ArrayKey::from_bytes(b"closed"), take_closed(host)?);
    Ok(Value::Array(r))
}

fn take_closed(host: &dyn Host) -> Result<Value, Thrown> {
    let mut a = PhpArray::new();
    for path in super::with_phar_wrapper(host, |pw| Ok(pw.closed.take()))? {
        a.push(Value::str(path));
    }
    Ok(Value::Array(a))
}

/// The file `path` with `data` in it, for
/// `method`; false after the warning that says why it does not open.
fn put_file(host: &mut dyn Host, method: &str, path: &[u8], data: &Source) -> Result<bool, Thrown> {
    if !crate::main::fopen_wrappers::check_open(host, method, path)? {
        return Ok(false);
    }
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC;
    let written = crate::zend::virtual_cwd::open(path, flags, 0o666)
        .and_then(|fd| data.copy(0, data.len(), &mut std::fs::File::from(fd)));
    let Err(e) = written else {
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

/// `__phardata_extract(string $to, array $entry, string $file, string
/// $method): bool|array|null` — an entry of the archive `$file` as the file
/// `$to`: false if that does not open, null if its mode cannot be set, and
/// in an array why the contents cannot be read.
pub fn fn_extract(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = String::from_utf8_lossy(&arg_bytes(args, 3)).into_owned();
    let path = arg_bytes(args, 0);
    let Value::Array(e) = super::deref(&args[1]) else {
        return Ok(Value::Null);
    };
    let item = Item(e);
    if !put_file(host, &method, &path, &Source::Mem(Vec::new()))? {
        return Ok(Value::Bool(false));
    }
    let src = source_of(host, &item)?;
    // (phar_extract_file looks at nothing but the bytes of an entry that is
    // not compressed)
    let contents = match (&src, item.int(b"pack")) {
        (Some(src), 0) if item.get(b"content").is_none() => {
            let e = item.packed();
            Ok(Contents::of(src, e.offset, e.stored()))
        }
        _ => item.open(src.as_ref(), &arg_bytes(args, 2)),
    };
    crate::flush_stream_diags(host, &method)?;
    let contents = match contents {
        Ok(c) => c,
        Err(why) => return Ok(why_value(why)),
    };
    let flags = libc::O_WRONLY | libc::O_TRUNC | libc::O_CLOEXEC;
    let copied = crate::zend::virtual_cwd::open(&path, flags, 0o666)
        .and_then(|fd| contents.copy(&mut std::fs::File::from(fd)));
    if copied.is_err() {
        return Ok(Value::Bool(false));
    }
    let mode = item.int(b"mode") as u32;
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
/// string $method, ?string $key, ?string $zip, bool $keep): string|array` —
/// phar_tar_flush or, with the metadata of a zip archive in `$zip`,
/// phar_zip_flush: the error text, or an array of the signature of type
/// `$sig` (0 for none) that was written, as signature_value(), and the
/// entries as they are now. With `$keep` the archive is made, and not put
/// into its file (startBuffering()).
pub fn fn_save(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    let items = items_of(&args[1]);
    let sources = sources_of(host, &items)?;
    let kind = arg_int(args, 3) as u32;
    let key = match super::deref(&args[5]) {
        Value::Null => None,
        v => Some(rhp_values::conv::to_string_bytes(&v)),
    };
    let zip = match super::deref(&args[6]) {
        Value::Null => None,
        v => Some(rhp_values::conv::to_string_bytes(&v)),
    };
    let comp = arg_int(args, 2) as u32;
    let made = match &zip {
        None => make_tar(&items, &sources, kind, key.as_deref(), &path),
        Some(meta) => make_zip(&items, &sources, meta, kind, key.as_deref(), &path)
            .map_err(|why| format!("phar zip flush of \"{}\" failed: {why}", shown(&path))),
    };
    let method = String::from_utf8_lossy(&arg_bytes(args, 4)).into_owned();
    crate::flush_stream_diags(host, &method)?;
    let made = match made {
        Ok(made) => made,
        Err(why) => {
            sync(host, &path, &items, &sources, zip.is_some())?;
            let mut why = raw(&why);
            // (spprintf's limit)
            why.truncate(4096);
            return Ok(Value::str(why));
        }
    };
    drop(sources);
    let mut src = made.file.into_source();
    if !rhp_values::conv::to_bool(&super::deref(&args[7])) {
        if comp == 0 {
            if !put_file(host, &method, &path, &src)? {
                return Ok(cannot_write(&path));
            }
            // (the file has the same bytes)
            if let Some(file) = Source::open(&path).filter(|s| s.len() == src.len()) {
                src = file;
            }
        } else {
            let mut packed = Spool::default();
            let done = source::pack_file(&src, comp, &mut packed);
            if done.is_err() || !put_file(host, &method, &path, &packed.into_source())? {
                return Ok(cannot_write(&path));
            }
        }
    }
    let src = Rc::new(src);
    let signature = made.signature.map(|hash| (kind, hash));
    let signed = signature
        .as_ref()
        .map_or(Value::Null, |(kind, hash)| signature_value(*kind, hash));
    // `phar://` reads the archive as it is open here
    let id = super::with_phar_wrapper(host, |pw| {
        let mut arc = match &made.now {
            Now::Tar(entries) => Tar {
                entries: entries.iter().flatten().cloned().collect(),
                signature: None,
                has_stub: false,
            }
            .into_archive(src.clone(), &path, comp),
            Now::Zip(entries) => zip_archive(src.clone(), &path, &items, entries),
        };
        arc.signature = signature;
        let gone = items.iter().filter(|(_, e)| e.flag(b"gone"));
        arc.ghosts = gone.map(|(_, e)| e.bytes(b"name")).collect();
        if let Some(meta) = zip {
            arc.meta = meta;
        }
        pw.replace(arc, None);
        pw.note_writable(&path);
        Ok(pw.source_id(&src))
    })?;
    let mut now = PhpArray::new();
    for (i, (k, item)) in items.into_iter().enumerate() {
        let mut e = item.0;
        // (one that was deleted keeps its place, whatever is there now)
        e.insert(ArrayKey::from_bytes(b"src"), Value::Int(id));
        let mut without = |keys: &[&[u8]]| {
            for k in keys {
                e.remove(&ArrayKey::from_bytes(k));
            }
        };
        match &made.now {
            Now::Tar(l) => {
                if let Some(t) = &l[i] {
                    without(&[
                        b"content", b"new", b"again", b"crc", b"comp", b"pack", b"head",
                    ]);
                    e.insert(ArrayKey::from_bytes(b"sum"), Value::Int(t.sum.into()));
                    place(&mut e, id, t.offset, t.size, t.size);
                }
            }
            Now::Zip(l) => {
                if let Some(z) = &l[i] {
                    without(&[
                        b"content", b"new", b"again", b"tried", b"sum", b"comp", b"pack",
                    ]);
                    put_packed(&mut e, id, z, true);
                }
            }
        }
        now.insert(k, Value::Array(e));
    }
    let mut r = PhpArray::new();
    r.push(signed);
    r.push(Value::Array(now));
    Ok(Value::Array(r))
}

/// `__phardata_sync(string $file, array $entries, bool $zip)`: `phar://`
/// has these entries, that no flush has put into the archive.
pub fn fn_sync(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let items = items_of(&args[1]);
    let sources = sources_of(host, &items)?;
    let zip = rhp_values::conv::to_bool(&super::deref(&args[2]));
    sync(host, &arg_bytes(args, 0), &items, &sources, zip)?;
    Ok(Value::Null)
}

fn sync(
    host: &dyn Host,
    path: &[u8],
    items: &Items,
    sources: &Sources,
    zip: bool,
) -> Result<(), Thrown> {
    let mut file = Spool::default();
    let mut now = Vec::with_capacity(items.len());
    for (_, item) in items {
        let mut e = item.packed();
        e.flags |= item.int(b"mode") as u32 & 0o777;
        e.timestamp = item.int(b"mtime") as u32;
        e.meta = item.bytes(b"meta");
        e.header = None;
        let from = std::mem::replace(&mut e.offset, file.len());
        // (what does not fit here cannot be read)
        let _ = match (item.get(b"content"), sources.get(&item.int(b"src"))) {
            (Some(c), _) => {
                e.flags &= 0o777;
                e.crc32 = crate::ext::zlib::zraw::crc32(&rhp_values::conv::to_string_bytes(&c));
                file.write_all(&rhp_values::conv::to_string_bytes(&c))
            }
            (None, Some(src)) => src.copy(from, e.csize, &mut file).map(|_| ()),
            _ => Ok(()),
        };
        if item.flag(b"lost") {
            e.offset = super::LOST;
        }
        now.push((!item.flag(b"gone")).then_some(e));
    }
    let mut arc = zip_archive(Rc::new(file.into_source()), path, items, &now);
    arc.zip = zip;
    super::with_phar_wrapper(host, |pw| {
        // (PharData's entries are still those in the other one)
        let known = pw.data.borrow().get(path).cloned();
        pw.replace(arc, None);
        if let Some(known) = known {
            pw.data.borrow_mut().insert(path.to_vec(), known);
        }
        Ok(())
    })
}

/// A new archive.
struct Made {
    file: Spool,
    now: Now,
    signature: Option<Vec<u8>>,
}

/// Its entries, none for one that was deleted.
enum Now {
    Tar(Vec<Option<Entry>>),
    Zip(Vec<Option<super::Entry>>),
}

type Items = [(ArrayKey, Item)];
type Sources = HashMap<i64, Rc<Source>>;

fn items_of(entries: &Value) -> Vec<(ArrayKey, Item)> {
    let Value::Array(list) = super::deref(entries) else {
        return Vec::new();
    };
    let item = |(k, e): (ArrayKey, &Value)| match super::deref(e) {
        Value::Array(e) => Some((k, Item(e))),
        _ => None,
    };
    list.iter().filter_map(item).collect()
}

fn sources_of(host: &dyn Host, items: &Items) -> Result<Sources, Thrown> {
    let mut sources = HashMap::new();
    for (_, e) in items {
        let id = e.int(b"src");
        if id != 0 && !sources.contains_key(&id) {
            if let Some(src) = source_of(host, e)? {
                sources.insert(id, src);
            }
        }
    }
    Ok(sources)
}

/// phar_tar_flush
fn make_tar(
    items: &Items,
    sources: &Sources,
    kind: u32,
    key: Option<&[u8]>,
    path: &[u8],
) -> Result<Made, String> {
    let mut file = Spool::default();
    let mut now = Vec::with_capacity(items.len());
    for (_, item) in items {
        if item.flag(b"gone") {
            now.push(None);
            continue;
        }
        let mut entry = Entry {
            name: item.bytes(b"name"),
            kind: match item.bytes(b"type")[..] {
                [kind] => kind,
                _ if item.flag(b"dir") => b'5',
                _ => b'0',
            },
            link: item.bytes(b"link"),
            offset: 0,
            size: 0,
            sum: 0,
            mtime: item.int(b"mtime"),
            mode: item.int(b"mode") as u32,
        };
        let contents = match item.flag(b"dir") {
            true => None,
            false => Some(item.open(sources.get(&item.int(b"src")), path)?),
        };
        if item.flag(b"lost") {
            return Err(format!(
                "tar-based phar \"{}\" cannot be created, contents of file \"{}\" could not be written, seek failed",
                shown(path),
                shown(&entry.name)
            ));
        }
        write(&mut file, &mut entry, contents.as_ref(), path)?;
        now.push(Some(entry));
    }
    let signature = match kind {
        0 => None,
        _ => Some(sign(&mut file, kind, key, path)?),
    };
    file.write_all(&[0; 1024])
        .map_err(|_| "unable to create temporary file".to_string())?;
    Ok(Made {
        file,
        now: Now::Tar(now),
        signature,
    })
}

/// phar_zip_flush
fn make_zip(
    items: &Items,
    sources: &Sources,
    archive_meta: &[u8],
    kind: u32,
    key: Option<&[u8]>,
    path: &[u8],
) -> Result<Made, String> {
    let (mut file, mut central) = (Spool::default(), Vec::new());
    let mut now = Vec::with_capacity(items.len());
    for (_, item) in items {
        if item.flag(b"gone") {
            now.push(None);
            continue;
        }
        let name = item.bytes(b"name");
        let meta = item.bytes(b"meta");
        if item.flag(b"lost") {
            return Err(format!(
                "unable to seek to start of file \"{}\" while creating zip-based phar \"{}\"",
                shown(&name),
                shown(path)
            ));
        }
        let comp = item.int(b"comp") as u32;
        let src = sources.get(&item.int(b"src"));
        let open = || {
            item.open(src, path).map_err(|_| {
                format!(
                    "unable to open file contents of file \"{}\" in zip-based phar \"{}\"",
                    shown(&name),
                    shown(path)
                )
            })
        };
        // (the bytes of an entry that did not change stay as they are, sound
        // or not)
        let changed = item.flag(b"new");
        let kept = item.get(b"content").is_none()
            && item.get(b"crc").is_some()
            && item.int(b"pack") as u32 == comp
            && !item.flag(b"again")
            && !(changed && comp == 0);
        let body = match src {
            _ if item.flag(b"dir") => Body::Dir,
            Some(src) if kept => {
                if changed {
                    open()?;
                }
                Body::Packed(src, item.packed())
            }
            _ => Body::New(open()?),
        };
        let entry = NewEntry {
            name: &name,
            flags: comp | (item.int(b"mode") as u32 & 0o777),
            mtime: item.int(b"mtime"),
            meta: &meta,
            body,
        };
        let put = zip::put(&mut file, &mut central, &entry).map_err(|_| {
            format!(
                "unable to write contents of file \"{}\" in zip-based phar \"{}\"",
                shown(&name),
                shown(path)
            )
        })?;
        now.push(Some(put));
    }
    let count = now.iter().flatten().count();
    let signature = zip::finish(&mut file, central, count, archive_meta, kind, key, path)?;
    Ok(Made {
        file,
        now: Now::Zip(now),
        signature,
    })
}

/// The zip archive `phar://` reads: `entries` of `items` in `src`.
fn zip_archive(
    src: Rc<Source>,
    path: &[u8],
    items: &Items,
    entries: &[Option<super::Entry>],
) -> PharArchive {
    let mut arc = PharArchive::empty(src, path);
    arc.zip = true;
    for ((_, item), e) in items.iter().zip(entries) {
        let name = item.bytes(b"name");
        let Some(e) = e else {
            arc.ghosts.push(name);
            continue;
        };
        arc.names.push(name.clone());
        if item.flag(b"dir") {
            if !e.meta.is_empty() {
                arc.dir_meta.insert(name.clone(), e.meta.clone());
            }
            arc.dirs.insert(name, (e.flags, e.timestamp));
        } else {
            arc.entries.insert(name, e.clone());
        }
    }
    arc.count = arc.names.len();
    arc
}

fn cannot_write(path: &[u8]) -> Value {
    Value::str(format!(
        "unable to open new phar \"{}\" for writing",
        shown(path)
    ))
}
