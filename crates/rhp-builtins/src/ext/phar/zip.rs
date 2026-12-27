//! zip.c: zip-based archives. phar takes the entries from the central
//! directory; an entry's metadata is its comment, and the archive's that of
//! the whole file.

use std::cell::RefCell;
use std::io::Read;
use std::rc::Rc;

use super::model::{
    limited, s, tmpfile_with, Archive, ArchiveRef, Entry, EntryRef, FpType, Meta, Phar, Why,
};
use super::native::{alias_ok, end_of_stub, now, old_file};
use super::sig;
use super::source::{self, Fp, Stream};
use super::tar::{named, ALIAS, STUB};
use super::{COMPRESSED, COMPRESSED_BZ2, COMPRESSED_GZ};
use crate::ext::zlib::zraw::crc32;

const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const END_LEN: usize = 22;
const SIGNATURE: &[u8] = b".phar/signature.bin";

fn u16le(b: &[u8], pos: usize) -> usize {
    usize::from(u16::from_le_bytes([b[pos], b[pos + 1]]))
}

fn u32at(b: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes([b[pos], b[pos + 1], b[pos + 2], b[pos + 3]])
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

/// phar_parse_zipfile: the archive in the zip `fp`, the file `fname`, but
/// for its place in the maps, and whether it has an alias in itself.
fn read(fp: Fp, fname: &[u8]) -> Result<(Archive, bool), Why> {
    let fail = |what: &str| {
        limited(format!(
            "phar error: {what} in zip-based phar \"{}\"",
            s(fname)
        ))
    };
    let total = fp.len();
    let tail_len = total.min(END_LEN + 65536);
    let tail = fp.read_some(total - tail_len, tail_len);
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
    let central = fp.read_some(directory, total.saturating_sub(directory));

    let mut phar = Archive {
        fname: fname.to_vec(),
        metadata: Meta::parsed(comment),
        is_zip: true,
        ..Archive::default()
    };
    phar.set_ext();
    let mut alias: Option<Vec<u8>> = None;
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
        let mut e = Entry {
            filename: name.to_vec(),
            is_dir,
            is_zip: true,
            header_offset: header,
            offset: header + LOCAL_LEN + name.len() + extra_len,
            compressed_filesize: u32at(c, 20),
            uncompressed_filesize: u32at(c, 24),
            crc32: u32at(c, 16),
            timestamp: unix_time(u16le(c, 12), u16le(c, 14)) as u32,
            flags: if is_dir { 0o777 } else { 0o666 },
            ..Entry::default()
        };
        let mut local = None;
        if !is_dir {
            let l = fp.read(header, LOCAL_LEN).ok_or_else(|| {
                fail("phar error: internal corruption (cannot read local file header)")
            })?;
            if u16le(&l, 26) != name.len() {
                return Err(fail("phar error: internal corruption (local file header does not match central directory)"));
            }
            e.offset = header + LOCAL_LEN + name.len() + u16le(&l, 28);
            local = Some(l);
        }
        e.offset_abs = e.offset;
        if name == SIGNATURE {
            if e.uncompressed_filesize > 0x10000 {
                return Err(fail("signatures larger than 64 KiB are not supported"));
            }
            let found = fp
                .read(e.offset, e.uncompressed_filesize as usize)
                .filter(|sig| sig.len() > 8)
                .ok_or_else(|| fail("signature cannot be read"))?;
            let kind = u32at(&found, 0);
            // the entries before it, its part of the directory and the
            // comment are what is signed
            let signed = Stream::temp();
            let _ = fp.copy(0, header, &signed);
            let _ = signed.append(&central[..before]);
            let _ = signed.append(comment);
            let hash = sig::check_signature(&signed, signed.len(), kind, &found[8..], fname);
            let hash = hash.map_err(|why| {
                let mut why = format!("signature cannot be verified: {why}");
                why.truncate(127);
                fail(&why)
            })?;
            phar.sig_flags = kind;
            phar.signature = Some(sig::hex(&hash));
            if i != count - 1 {
                return Err(fail("entries exist after signature, invalid phar"));
            }
            continue;
        }
        phar.add_virtual_dirs(name);
        let extra_ok = take(&mut pos, extra_len)
            .and_then(|extra| read_extra(extra, &mut e.timestamp, &mut e.flags));
        if extra_len > 0 && extra_ok.is_none() {
            return Err(fail(
                "Unable to process extra field header for file in central directory",
            ));
        }
        e.flags |= compression(u16le(c, 10)).map_err(|why| fail(&why))?;
        let meta = take(&mut pos, comment_len)
            .ok_or_else(|| fail("unable to read in file comment, truncated"))?;
        e.metadata = Meta::parsed(meta);
        if let Some(l) = local.filter(|_| alias.is_none() && name == ALIAS) {
            if l[14..26] != c[16..28] {
                return Err(fail("phar error: internal corruption of zip-based phar (local header of alias does not match central directory)"));
            }
            let len = e.uncompressed_filesize as usize;
            let packed = fp.reader(e.offset, usize::MAX - e.offset);
            let mut from: Box<dyn Read> = match e.flags & COMPRESSED {
                0 => Box::new(packed),
                COMPRESSED_GZ => Box::new(flate2::read::DeflateDecoder::new(packed)),
                _ => Box::new(bzip2::read::BzDecoder::new(packed)),
            };
            let mut text = Vec::new();
            let _ = from.by_ref().take(len as u64).read_to_end(&mut text);
            if text.is_empty() {
                return Err(fail("unable to read in alias, truncated"));
            }
            e.uncompressed_filesize = text.len() as u32;
            alias = Some(text);
        }
        e.set_inode(fname);
        // (the first entry of a name counts)
        phar.manifest.add(name, Rc::new(RefCell::new(e)));
    }
    phar.is_data = !phar.manifest.contains(STUB);
    if !phar.is_data && phar.signature.is_none() && super::ini_flag(b"phar.require_hash") {
        return Err(fail("signature is missing"));
    }
    if let Some(alias) = &alias {
        if !alias_ok(alias) {
            return Err(fail(&format!("invalid alias \"{}\"", s(alias))));
        }
    }
    phar.fp = Some(fp);
    let own = alias.is_some();
    phar.alias = alias;
    Ok((phar, own))
}

impl Phar {
    pub(super) fn parse_zip(
        &self,
        fp: Fp,
        fname: &[u8],
        alias: Option<&[u8]>,
    ) -> Result<ArchiveRef, Why> {
        let (mut phar, own) = read(fp, fname)?;
        phar.is_temporary_alias = !own;
        let alias = phar.alias.clone().or(alias.map(<[u8]>::to_vec));
        if let Some(alias) = &alias {
            let holder = self.alias_map.borrow().get(alias).cloned();
            if holder.is_some_and(|h| !self.free_alias(&h)) {
                // (php has the new one in the map by now, unless the archive
                // is open, and that goes then)
                self.close(fname);
                let kind = if own { "implicit" } else { "explicit" };
                return Err(limited(format!(
                    "phar error: Unable to add zip-based phar \"{}\" with {kind} alias, alias is already in use",
                    s(fname)
                )));
            }
        }
        phar.alias = Some(alias.clone().unwrap_or_else(|| fname.to_vec()));
        Ok(self.register(phar, alias.as_deref()))
    }

    /// phar_zip_flush
    pub(super) fn flush_zip(
        &self,
        phar: &ArchiveRef,
        user_stub: Option<&[u8]>,
        is_default_stub: bool,
    ) -> Result<bool, Why> {
        const NEWSTUB: &[u8] = b"<?php // zip-based phar archive stub file\n__HALT_COMPILER();";
        let fname = phar.borrow().fname.clone();
        let entry = |name: &[u8], data: &[u8]| {
            Rc::new(RefCell::new(Entry {
                flags: 0o666,
                timestamp: now(),
                is_modified: true,
                is_zip: true,
                fp_type: FpType::Mod,
                fp: Some(tmpfile_with(data)),
                filename: name.to_vec(),
                uncompressed_filesize: data.len() as u32,
                compressed_filesize: data.len() as u32,
                ..Entry::default()
            }))
        };
        if !phar.borrow().is_data {
            let alias = phar.borrow().own_alias().to_vec();
            {
                let mut p = phar.borrow_mut();
                if !p.is_temporary_alias && !alias.is_empty() {
                    p.manifest.update(ALIAS, entry(ALIAS, &alias));
                } else {
                    p.manifest.remove(ALIAS);
                }
            }
            // register the alias
            if !alias.is_empty() {
                self.get_archive(&fname, Some(&alias))?;
            }
            let mut p = phar.borrow_mut();
            match user_stub.filter(|_| !is_default_stub) {
                Some(stub) => {
                    let end = end_of_stub(stub).ok_or_else(|| {
                        format!("illegal stub for zip-based phar \"{}\"", s(&fname))
                    })?;
                    let stub = entry(STUB, &[&stub[..end], b" ?>\r\n"].concat());
                    p.manifest.update(STUB, stub);
                }
                None if is_default_stub || !p.manifest.contains(STUB) => {
                    p.manifest.update(STUB, entry(STUB, NEWSTUB));
                }
                None => {}
            }
        }
        let old = old_file(&phar.borrow());
        let failed =
            |why: Why| limited(format!("phar zip flush of \"{}\" failed: {why}", s(&fname)));
        {
            let mut p = phar.borrow_mut();
            if !p.is_data && p.sig_flags == 0 {
                p.sig_flags = 0x0003;
            }
        }
        let mut pass = Pass {
            files: Stream::temp(),
            central: Vec::new(),
            old,
            count: 0,
        };
        for (name, e) in named(phar) {
            if e.borrow().is_mounted {
                continue;
            }
            if e.borrow().is_deleted {
                // (what is in use stays until it is closed)
                if e.borrow().can_remove() {
                    phar.borrow_mut().manifest.remove(&name);
                }
                continue;
            }
            self.write_zip_entry(phar, &e, &mut pass).map_err(failed)?;
        }
        let meta = phar.borrow().metadata.clone();
        let no_temp = |_| failed("unable to open temporary file".to_string());
        // phar_zip_applysignature
        if !phar.borrow().is_data || phar.borrow().sig_flags != 0 {
            let signed = Stream::temp();
            let len = pass.files.len();
            pass.files.copy(0, len, &signed).map_err(no_temp)?;
            signed.append(&pass.central).map_err(no_temp)?;
            signed.append(meta.bytes()).map_err(no_temp)?;
            let signature = self
                .create_signature(&mut phar.borrow_mut(), &signed)
                .map_err(|why| {
                    failed(format!(
                        "phar error: unable to write signature to zip-based phar: {why}"
                    ))
                })?;
            let kind = phar.borrow().sig_flags;
            let e = entry(SIGNATURE, &sig::entry(kind, &signature));
            {
                // (it has neither a time nor permissions)
                let mut e = e.borrow_mut();
                e.flags = 0;
                e.timestamp = 0;
                e.is_zip = false;
            }
            self.write_zip_entry(phar, &e, &mut pass).map_err(failed)?;
        }
        let at = pass.files.len();
        let mut end = pass.central;
        let central_len = end.len();
        end.extend(b"PK\x05\x06\0\0\0\0");
        for _ in 0..2 {
            end.extend((pass.count as u16).to_le_bytes());
        }
        end.extend((central_len as u32).to_le_bytes());
        end.extend((at as u32).to_le_bytes());
        end.extend((meta.bytes().len() as u16).to_le_bytes());
        end.extend(meta.bytes());
        pass.files
            .append(&end)
            .map_err(|_| failed("unable to write central-directory".to_string()))?;
        self.finish_flush(&mut phar.borrow_mut(), pass.files)?;
        Ok(true)
    }

    /// phar_zip_changed_apply_int: writes an entry, and its record in the
    /// central directory.
    fn write_zip_entry(
        &self,
        phar: &ArchiveRef,
        entry: &EntryRef,
        pass: &mut Pass,
    ) -> Result<(), Why> {
        let fname = phar.borrow().fname.clone();
        phar.borrow_mut().add_virtual_dirs(&entry.borrow().filename);
        let of = |what: &str, how: &str| {
            format!(
                "unable to {what} file \"{}\" {how} \"{}\"",
                s(&entry.borrow().filename),
                s(&fname)
            )
        };
        let comp = entry.borrow().flags & COMPRESSED;
        // what is written, or none for what the old archive has
        let mut contents: Option<(Fp, usize)> = None;
        let (is_dir, is_modified) = {
            let e = entry.borrow();
            (e.is_dir, e.is_modified)
        };
        let mut sums = None;
        if is_modified && is_dir {
            let mut e = entry.borrow_mut();
            e.is_modified = false;
            if e.fp_type == FpType::Mod {
                e.fp = None;
                e.fp_type = FpType::Fp;
            }
            sums = Some((0, 0, 0));
        } else if is_modified {
            self.open_entry_fp(phar, entry, false)
                .map_err(|_| of("open file contents of", "in zip-based phar"))?;
            // (it may be compressed already, as when chmod() changed it)
            let (flags, old_flags) = {
                let e = entry.borrow();
                (e.flags, e.old_flags)
            };
            if comp == 0 || (old_flags != flags && old_flags != 0) {
                let no_seek = || of("seek to start of", "while creating zip-based phar");
                let from = self.seek_efp(phar, entry, false).ok_or_else(no_seek)?;
                let file = self.get_efp(phar, entry, false).ok_or_else(no_seek)?;
                let mut e = entry.borrow_mut();
                let size = e.uncompressed_filesize as usize;
                e.crc32 = file.crc32(from, size);
                if comp == 0 {
                    e.compressed_filesize = e.uncompressed_filesize;
                    contents = Some((file, from));
                } else {
                    let packed = Stream::temp();
                    let done =
                        source::pack(&file, from, size, comp & COMPRESSED_GZ, false, &packed);
                    if done.is_err() {
                        drop(e);
                        return Err(of(
                            "copy compressed file contents of",
                            "while creating new phar",
                        ));
                    }
                    e.compressed_filesize = packed.len() as u32;
                    e.old_flags = e.flags;
                    contents = Some((packed, 0));
                }
            }
        }
        let mut e = entry.borrow_mut();
        let (crc, csize, size) =
            sums.unwrap_or((e.crc32, e.compressed_filesize, e.uncompressed_filesize));
        let method: u16 = match comp {
            0 => 0,
            c if c & COMPRESSED_BZ2 != 0 => 12,
            _ => 8,
        };
        let (time, date) = dos_time(i64::from(e.timestamp));
        let slash: &[u8] = if is_dir { b"/" } else { b"" };
        let name = [&e.filename, slash].concat();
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
        for v in [crc, csize, size] {
            both.extend(v.to_le_bytes());
        }
        both.extend((name.len() as u16).to_le_bytes());
        both.extend((extra.len() as u16).to_le_bytes());

        e.header_offset = pass.files.len();
        let local = [b"PK\x03\x04\0\0", &both[..], &name, &extra].concat();
        let why = |what: &str, how: &str| {
            format!(
                "unable to {what} file \"{}\" {how} \"{}\"",
                s(&e.filename),
                s(&fname)
            )
        };
        if pass.files.append(&local).is_err() {
            return Err(why("write local file header of", "to zip-based phar"));
        }
        let meta = e.metadata.bytes();
        let central = &mut pass.central;
        central.extend(b"PK\x01\x02\0\0\0\0");
        central.extend(&both);
        central.extend((meta.len() as u16).to_le_bytes());
        central.extend([0; 8]);
        central.extend((e.header_offset as u32).to_le_bytes());
        central.extend(&name);
        central.extend(&extra);
        central.extend(meta);

        let offset = pass.files.len();
        match (&contents, &pass.old) {
            (Some((file, from)), _) => {
                if file.copy(*from, csize as usize, &pass.files).is_err() {
                    return Err(why("write contents of", "in zip-based phar"));
                }
            }
            (None, old) if !is_dir && csize != 0 => {
                let done = old
                    .as_ref()
                    .and_then(|old| old.copy(e.offset_abs, csize as usize, &pass.files).ok());
                if done.is_none() {
                    return Err(why("copy contents of", "while creating zip-based phar"));
                }
            }
            _ => {}
        }
        e.is_modified = false;
        e.fp = None;
        e.offset = offset;
        e.offset_abs = offset;
        e.fp_type = FpType::Fp;
        pass.count += 1;
        Ok(())
    }
}

/// struct _phar_zip_pass
struct Pass {
    files: Fp,
    central: Vec<u8>,
    old: Option<Fp>,
    count: usize,
}

/// phar_postprocess_file's look at the local header of the entry `e` of the
/// archive `fname`: where its contents begin.
pub(super) fn check_local(src: &Stream, fname: &[u8], e: &Entry) -> Result<usize, Why> {
    let header = e.header_offset;
    let broken = |what: &str, after: &str| {
        Err(format!(
            "phar error: internal corruption of zip-based phar \"{}\" ({what} \"{}\"{after})",
            s(fname),
            s(&e.filename)
        ))
    };
    let Some(local) = src.read(header, LOCAL_LEN) else {
        return broken("cannot read local file header for file", "");
    };
    let start = header + LOCAL_LEN + u16le(&local, 26) + u16le(&local, 28);
    let mut sums = [u32at(&local, 14), u32at(&local, 18), u32at(&local, 22)];
    if u16le(&local, 6) & 8 != 0 {
        let Some(desc) = src.read(start + e.compressed_filesize as usize, 16) else {
            return broken("cannot read local data descriptor for file", "");
        };
        // (old ones have no signature)
        let from = if desc.starts_with(b"PK") { 4 } else { 0 };
        sums = [0, 4, 8].map(|i| u32at(&desc, from + i));
    }
    if e.filename.len() != u16le(&local, 26)
        || sums != [e.crc32, e.compressed_filesize, e.uncompressed_filesize]
    {
        return broken("local header of file", " does not match central directory");
    }
    Ok(start)
}
