//! Zip-based archives (php-src `ext/phar/zip.c`): `read` is
//! phar_parse_zipfile, which takes the entries from the central directory,
//! and `put` and `finish` are phar_zip_flush.

use std::collections::HashMap;
use std::io::{self, Write};
use std::rc::Rc;

use super::source::{in_memory, shown, Contents, Source, Spool};
use super::{check_signature, tar, u32le, Entry, PharArchive, COMPRESSED_BZ2, COMPRESSED_GZ};
use crate::ext::zlib::zraw::crc32;

const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const END_LEN: usize = 22;
/// The signature is the entry of this name.
const SIGNATURE: &[u8] = b".phar/signature.bin";

fn u16le(b: &[u8], pos: usize) -> usize {
    usize::from(u16::from_le_bytes([b[pos], b[pos + 1]]))
}

fn u32at(b: &[u8], pos: usize) -> u32 {
    u32le(b, pos).unwrap_or_default()
}

/// phar_find_eocd: the last end record whose comment ends the file.
fn find_end(tail: &[u8]) -> Option<usize> {
    (0..=tail.len().checked_sub(END_LEN)?).rev().find(|&at| {
        tail[at..].starts_with(b"PK\x05\x06") && at + END_LEN + u16le(tail, at + 20) == tail.len()
    })
}

/// phar_zip_d2u_time
fn unix_time(time: usize, date: usize) -> i64 {
    // SAFETY: both functions are given a `tm` that lives here
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        tm.tm_year = ((date >> 9) & 127) as i32 + 80;
        tm.tm_mon = ((date >> 5) & 15) as i32 - 1;
        tm.tm_mday = (date & 31) as i32;
        tm.tm_hour = ((time >> 11) & 31) as i32;
        tm.tm_min = ((time >> 5) & 63) as i32;
        tm.tm_sec = ((time << 1) & 62) as i32;
        libc::mktime(&mut tm)
    }
}

/// phar_zip_u2d_time: the time and the date.
fn dos_time(time: i64) -> (u16, u16) {
    // SAFETY: as above
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(time as libc::time_t), &mut tm);
        tm
    };
    if tm.tm_year < 80 {
        // the earliest date there is
        return (0, (1 << 5) + 1);
    }
    let date = ((tm.tm_year - 80) << 9) + ((tm.tm_mon + 1) << 5) + tm.tm_mday;
    let time = (tm.tm_hour << 11) + (tm.tm_min << 5) + (tm.tm_sec >> 1);
    (time as u16, date as u16)
}

/// phar_zip_process_extra: the time and the permissions in the extra
/// fields; None if they are not sound.
fn read_extra(mut extra: &[u8], timestamp: &mut u32, flags: &mut u32) -> Option<()> {
    while !extra.is_empty() {
        let (tag, size) = (extra.get(..2)?, extra.get(2..4)?);
        let size = u16le(size, 0);
        let data = &extra[4..];
        if size > data.len() {
            return None;
        }
        if tag == b"UT" && size >= 5 {
            if data[0] & 1 != 0 {
                *timestamp = u32at(data, 1);
            }
        } else if tag == b"nu" {
            // crc32, permissions, length of a link, user, group (some
            // archives leave the crc32 out of the size)
            let size = if size == 10 { 14 } else { size };
            if size < 14 || size > data.len() {
                return None;
            }
            *flags = u16le(data, 4) as u32 & 0o777;
            extra = &data[size..];
            continue;
        }
        extra = &data[size..];
    }
    Some(())
}

/// The flag of a compression method, or why it cannot be read.
fn compression(method: usize) -> Result<u32, String> {
    let name = match method {
        0 => return Ok(0),
        8 => return Ok(COMPRESSED_GZ),
        12 => return Ok(COMPRESSED_BZ2),
        1 => "Shrunk",
        2..=5 => "Reduce",
        6 => "Implode",
        7 => "Tokenize",
        9 => "Deflate64",
        10 => "PKWare Implode/old IBM TERSE",
        14 => "LZMA",
        18 => "IBM TERSE",
        19 => "IBM LZ77",
        97 => "WavPack",
        98 => "PPMd",
        _ => "unknown",
    };
    Err(format!(
        "unsupported compression method ({name}) used in this zip"
    ))
}

/// phar_parse_zipfile. With `verify` off the signature is taken as it is.
pub(super) fn read(src: Source, path: &[u8], verify: bool) -> Result<PharArchive, String> {
    let shown_path = shown(path);
    let fail = |what: &str| format!("phar error: {what} in zip-based phar \"{shown_path}\"");
    let tail_len = src.len().min(END_LEN + 65536);
    let tail = src
        .read_at(src.len() - tail_len, tail_len)
        .map(|t| t.into_owned())
        .unwrap_or_default();
    let end = find_end(&tail).ok_or_else(|| fail("end of central directory not found"))?;
    let end = &tail[end..];
    if u16le(end, 4) != 0 || u16le(end, 6) != 0 {
        return Err(fail(
            "split archives spanning multiple zips cannot be processed",
        ));
    }
    let count = u16le(end, 10);
    if u16le(end, 8) != count {
        return Err(fail(
            "corrupt zip archive, conflicting file count in end of central directory record",
        ));
    }
    let comment = &end[END_LEN..];
    let directory = u32at(end, 16) as usize;
    let central = src
        .read_at(directory, src.len().saturating_sub(directory))
        .map(|c| c.into_owned())
        .unwrap_or_default();

    let mut arc = PharArchive {
        src: Rc::new(src),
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
        meta: comment.to_vec(),
        halt_offset: 0,
        tar: None,
        zip: true,
    };
    let mut alias = None;
    let mut pos = 0;
    for i in 0..count {
        let before = pos;
        let take = |pos: &mut usize, len: usize| {
            let part = central.get(*pos..*pos + len)?;
            *pos += len;
            Some(part)
        };
        let c = take(&mut pos, CENTRAL_LEN)
            .ok_or_else(|| fail("unable to read central directory entry, truncated"))?;
        if !c.starts_with(b"PK\x01\x02") {
            return Err(fail(
                "corrupted central directory entry, no magic signature",
            ));
        }
        if u16le(c, 8) & 1 != 0 {
            return Err(fail("Cannot process encrypted zip files"));
        }
        let (name_len, extra_len, comment_len) = (u16le(c, 28), u16le(c, 30), u16le(c, 32));
        if name_len == 0 {
            return Err(fail(
                "Cannot process zips created from stdin (zero-length filename)",
            ));
        }
        let mut name = take(&mut pos, name_len)
            .ok_or_else(|| fail("unable to read in filename from central directory, truncated"))?;
        let is_dir = name.ends_with(b"/");
        if is_dir && name.len() > 1 {
            name = &name[..name.len() - 1];
        }
        let header = u32at(c, 42) as usize;
        let mut entry = Entry {
            offset: header + LOCAL_LEN + name.len() + extra_len,
            csize: u32at(c, 20) as usize,
            usize_: u32at(c, 24) as usize,
            flags: if is_dir { 0o777 } else { 0o666 },
            timestamp: unix_time(u16le(c, 12), u16le(c, 14)) as u32,
            crc32: u32at(c, 16),
            meta: Vec::new(),
            header: Some(header),
        };
        let mut local = None;
        if !is_dir {
            let l = arc
                .src
                .read_at(header, LOCAL_LEN)
                .ok_or_else(|| {
                    fail("phar error: internal corruption (cannot read local file header)")
                })?
                .into_owned();
            if u16le(&l, 26) != name.len() {
                return Err(fail("phar error: internal corruption (local file header does not match central directory)"));
            }
            entry.offset = header + LOCAL_LEN + name.len() + u16le(&l, 28);
            local = Some(l);
        }
        if name == SIGNATURE {
            if entry.usize_ > 0x10000 {
                return Err(fail("signatures larger than 64 KiB are not supported"));
            }
            let sig = arc
                .src
                .read_at(entry.offset, entry.usize_)
                .filter(|s| s.len() > 8)
                .ok_or_else(|| fail("signature cannot be read"))?
                .into_owned();
            let kind = u32at(&sig, 0);
            let hash = if verify {
                // the entries before it, its part of the directory and the
                // comment are what is signed
                let mut signed = Spool::default();
                let _ = arc.src.copy(0, header, &mut signed);
                let _ = signed.write_all(&central[..before]);
                let _ = signed.write_all(comment);
                let signed = signed.into_source();
                check_signature(&signed, signed.len(), kind, &sig[8..], path).map_err(|why| {
                    let mut why = format!("signature cannot be verified: {why}");
                    why.truncate(127);
                    fail(&why)
                })?
            } else {
                sig[8..].to_vec()
            };
            arc.signature = Some((kind, hash));
            if i != count - 1 {
                return Err(fail("entries exist after signature, invalid phar"));
            }
            continue;
        }
        let extra_ok = take(&mut pos, extra_len)
            .and_then(|extra| read_extra(extra, &mut entry.timestamp, &mut entry.flags));
        if extra_len > 0 && extra_ok.is_none() {
            return Err(fail(
                "Unable to process extra field header for file in central directory",
            ));
        }
        entry.flags |= compression(u16le(c, 10)).map_err(|e| fail(&e))?;
        entry.meta = take(&mut pos, comment_len)
            .ok_or_else(|| fail("unable to read in file comment, truncated"))?
            .to_vec();
        if let Some(l) = local.filter(|_| alias.is_none() && name == b".phar/alias.txt") {
            if l[14..26] != c[16..28] {
                return Err(fail("phar error: internal corruption of zip-based phar (local header of alias does not match central directory)"));
            }
            let mut text = arc.unpacked(&entry).unwrap_or_default();
            text.truncate(entry.usize_);
            if text.is_empty() {
                return Err(fail("unable to read in alias, truncated"));
            }
            entry.usize_ = text.len();
            alias = Some(text);
        }
        if arc.entries.contains_key(name) || arc.dirs.contains_key(name) {
            // (the first entry of a name counts)
            continue;
        }
        arc.names.push(name.to_vec());
        if is_dir {
            arc.dirs
                .insert(name.to_vec(), (entry.flags, entry.timestamp));
            if !entry.meta.is_empty() {
                arc.dir_meta.insert(name.to_vec(), entry.meta);
            }
        } else {
            arc.entries.insert(name.to_vec(), entry);
        }
    }
    arc.count = arc.names.len();
    let has_stub = arc.entries.contains_key(&b".phar/stub.php"[..]);
    if has_stub && arc.signature.is_none() && super::require_hash() {
        return Err(fail("signature is missing"));
    }
    if let Some(alias) = alias {
        if !tar::alias_ok(&alias) {
            let alias = shown(tar::cstr(&alias));
            return Err(fail(&format!("invalid alias \"{alias}\"")));
        }
        arc.alias = alias;
    }
    arc.tar = Some(has_stub);
    Ok(arc)
}

/// phar_postprocess_file's look at the local header of the entry `name` of
/// the archive `path`: where its contents begin.
pub(super) fn check_local(
    src: &Source,
    path: &[u8],
    name: &[u8],
    e: &Entry,
    header: usize,
) -> Result<usize, String> {
    let broken = |what: &str, after: &str| {
        Err(format!(
            "phar error: internal corruption of zip-based phar \"{}\" ({what} \"{}\"{after})",
            shown(path),
            shown(name)
        ))
    };
    let Some(local) = src.read_at(header, LOCAL_LEN) else {
        return broken("cannot read local file header for file", "");
    };
    let start = header + LOCAL_LEN + u16le(&local, 26) + u16le(&local, 28);
    let mut sums = [u32at(&local, 14), u32at(&local, 18), u32at(&local, 22)];
    if u16le(&local, 6) & 8 != 0 {
        let Some(desc) = src.read_at(start + e.csize, 16) else {
            return broken("cannot read local data descriptor for file", "");
        };
        // (old ones have no signature)
        let from = if desc.starts_with(b"PK") { 4 } else { 0 };
        sums = [0, 4, 8].map(|i| u32at(&desc, from + i));
    }
    if name.len() != u16le(&local, 26) || sums != [e.crc32, e.csize as u32, e.usize_ as u32] {
        return broken("local header of file", " does not match central directory");
    }
    Ok(start)
}

/// How an entry is written.
pub(super) enum Body<'a> {
    Dir,
    /// The bytes that are in the archive already, with their sizes and
    /// crc32.
    Packed(&'a Source, Entry),
    /// Contents, compressed as the flags say.
    New(Contents),
}

/// An entry to be written.
pub(super) struct NewEntry<'a> {
    pub name: &'a [u8],
    /// The compression and the permissions.
    pub flags: u32,
    pub mtime: i64,
    pub meta: &'a [u8],
    pub body: Body<'a>,
}

/// phar_zip_changed_apply_int: the entry behind `files`, and its record
/// behind `central`. Returns what an entry with it has.
pub(super) fn put(files: &mut Spool, central: &mut Vec<u8>, e: &NewEntry) -> io::Result<Entry> {
    let method: u16 = match e.flags & (COMPRESSED_GZ | COMPRESSED_BZ2) {
        _ if matches!(e.body, Body::Dir) => 0,
        0 => 0,
        COMPRESSED_GZ => 8,
        _ => 12,
    };
    let mut packed = None;
    let (crc, csize, size) = match &e.body {
        Body::Dir => (0, 0, 0),
        Body::Packed(_, p) => (p.crc32, p.csize, p.usize_),
        Body::New(c) if method == 0 => (c.crc32(), c.len, c.len),
        Body::New(c) => {
            let mut out = Spool::default();
            c.pack(e.flags & (COMPRESSED_GZ | COMPRESSED_BZ2), &mut out)?;
            (c.crc32(), packed.insert(out).len(), c.len)
        }
    };
    let (time, date) = dos_time(e.mtime);
    let slash: &[u8] = match e.body {
        Body::Dir => b"/",
        _ => b"",
    };
    let name = [e.name, slash].concat();
    let perms = ((e.flags & 0o777) as u16).to_le_bytes();
    let mut extra = b"nu\x0e\0".to_vec();
    extra.extend(crc32(&perms).to_le_bytes());
    extra.extend(perms);
    extra.resize(18, 0);

    // what both headers have, from the flags on: names are UTF-8
    let mut both = Vec::new();
    for v in [1 << 11, method, time, date] {
        both.extend(v.to_le_bytes());
    }
    for v in [crc, csize as u32, size as u32] {
        both.extend(v.to_le_bytes());
    }
    both.extend((name.len() as u16).to_le_bytes());
    both.extend((extra.len() as u16).to_le_bytes());

    let header = files.len();
    files.write_all(b"PK\x03\x04\0\0")?;
    files.write_all(&both)?;
    files.write_all(&name)?;
    files.write_all(&extra)?;
    let offset = files.len();
    match &e.body {
        Body::Dir => {}
        Body::Packed(src, p) => {
            src.copy(p.offset, p.csize, files)?;
        }
        Body::New(c) => match packed {
            None => c.pack(0, files)?,
            Some(p) => {
                p.into_source().copy(0, csize, files)?;
            }
        },
    }
    central.extend(b"PK\x01\x02\0\0\0\0");
    central.extend(&both);
    central.extend((e.meta.len() as u16).to_le_bytes());
    central.extend([0; 8]);
    central.extend((header as u32).to_le_bytes());
    central.extend(&name);
    central.extend(&extra);
    central.extend(e.meta);
    Ok(Entry {
        offset,
        csize,
        usize_: size,
        flags: e.flags,
        timestamp: e.mtime as u32,
        crc32: crc,
        meta: e.meta.to_vec(),
        header: Some(header),
    })
}

/// The end of phar_zip_flush: the signature `kind` asks for (0: none), the
/// `central` directory of the `count` entries in `files`, and the archive's
/// metadata `meta`.
pub(super) fn finish(
    files: &mut Spool,
    mut central: Vec<u8>,
    mut count: usize,
    meta: &[u8],
    kind: u32,
    key: Option<&[u8]>,
    path: &[u8],
) -> Result<Option<Vec<u8>>, String> {
    let broken = |_| "unable to create temporary file".to_string();
    let mut signature = None;
    if kind != 0 {
        let end = files.len();
        files.write_all(&central).map_err(broken)?;
        files.write_all(meta).map_err(broken)?;
        let signed = files.view().map_err(broken)?;
        let hash = tar::signature(&signed, kind, key, path).map_err(|why| {
            format!("phar error: unable to write signature to zip-based phar: {why}")
        })?;
        drop(signed);
        files.truncate(end).map_err(broken)?;
        let data = [
            &kind.to_le_bytes()[..],
            &(hash.len() as u32).to_le_bytes(),
            &hash,
        ]
        .concat();
        let entry = NewEntry {
            name: SIGNATURE,
            flags: 0,
            mtime: 0,
            meta: b"",
            body: Body::New(in_memory(data)),
        };
        put(files, &mut central, &entry).map_err(broken)?;
        count += 1;
        signature = Some(hash);
    }
    let directory = files.len() as u32;
    let mut end = b"PK\x05\x06\0\0\0\0".to_vec();
    for _ in 0..2 {
        end.extend((count as u16).to_le_bytes());
    }
    end.extend((central.len() as u32).to_le_bytes());
    end.extend(directory.to_le_bytes());
    end.extend((meta.len() as u16).to_le_bytes());
    end.extend(meta);
    files.write_all(&central).map_err(broken)?;
    files.write_all(&end).map_err(broken)?;
    Ok(signature)
}
