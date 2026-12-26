//! tar.c: tar-based archives. phar writes a header layout of its own (ustar
//! magic, mode / size / mtime as 7/11/11 octal digits, uid/gid left empty,
//! names over 100 bytes split into `prefix`), followed by two zero blocks;
//! the stub, the alias, the signature and all metadata are entries in
//! `.phar`.

use std::cell::RefCell;
use std::rc::Rc;

use super::model::{
    cstr, limited, s, tmpfile_with, Archive, ArchiveRef, Entry, EntryRef, FpType, Meta, Phar, Why,
};
use super::native::{alias_ok, end_of_stub, now};
use super::sig::{self, check_signature};
use super::source::{Fp, Stream};

pub(super) const STUB: &[u8] = b".phar/stub.php";
pub(super) const ALIAS: &[u8] = b".phar/alias.txt";
const SIGNATURE: &[u8] = b".phar/signature.bin";
const METADATA: &[u8] = b".phar/.metadata.bin";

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

/// The name an entry of the metadata of other entries has it for
/// (`.phar/.metadata/<name>/.metadata.bin`).
fn metadata_of(name: &[u8]) -> Option<&[u8]> {
    // sizeof(".phar/.metadata/") - 1, sizeof("/.metadata.bin") - 1
    (name.len() >= 31).then(|| &name[16..name.len() - 14])
}

impl Archive {
    /// phar_tar_process_metadata; false if something has its metadata twice.
    fn process_metadata(&mut self, entry: &EntryRef, data: &[u8]) -> bool {
        let name = entry.borrow().filename.clone();
        let of = metadata_of(&name).and_then(|of| self.manifest.get(of));
        let meta = Meta::parsed(data);
        if name == METADATA {
            if self.metadata.has_data() {
                return false;
            }
            self.metadata = meta;
        } else if let Some(of) = of {
            let mut of = of.borrow_mut();
            if of.metadata.has_data() {
                return false;
            }
            of.metadata = meta;
        } else {
            entry.borrow_mut().metadata = meta;
        }
        true
    }
}

impl Phar {
    /// phar_parse_tarfile: the (decompressed) tar `fp`, the file `fname`.
    pub(super) fn parse_tar(
        &self,
        fp: Fp,
        fname: &[u8],
        alias: Option<&[u8]>,
        compression: u32,
    ) -> Result<ArchiveRef, Why> {
        let mut phar = read(&fp, fname).map_err(limited)?;
        phar.flags = compression;
        phar.fname = fname.to_vec();
        phar.fp = Some(fp);
        phar.set_ext();
        // (an empty one counts)
        let own = phar.alias.is_some();
        phar.is_temporary_alias = !own;
        if self.fname_map.borrow().contains(fname) {
            return Err(limited(format!(
                "phar error: Unable to add tar-based phar \"{}\" to phar registry",
                s(fname)
            )));
        }
        let alias = phar.alias.clone().or(alias.map(<[u8]>::to_vec));
        if let Some(alias) = &alias {
            let holder = self.alias_map.borrow().get(alias).cloned();
            if holder.is_some_and(|h| !self.free_alias(&h)) {
                return Err(limited(format!(
                    "phar error: Unable to add tar-based phar \"{}\", alias is already in use",
                    s(fname)
                )));
            }
        }
        phar.alias = Some(alias.clone().unwrap_or_else(|| fname.to_vec()));
        Ok(self.register(phar, alias.as_deref()))
    }

    /// phar_tar_flush
    pub(super) fn flush_tar(
        &self,
        phar: &ArchiveRef,
        user_stub: Option<&[u8]>,
        is_default_stub: bool,
    ) -> Result<bool, Why> {
        const NEWSTUB: &[u8] = b"<?php // tar-based phar archive stub file\n__HALT_COMPILER();";
        let fname = phar.borrow().fname.clone();
        let entry = |name: &[u8], data: &[u8]| Entry {
            flags: 0o666,
            timestamp: now(),
            is_modified: true,
            is_crc_checked: true,
            is_tar: true,
            tar_type: b'0',
            fp_type: FpType::Mod,
            fp: Some(tmpfile_with(data)),
            filename: name.to_vec(),
            uncompressed_filesize: data.len() as u32,
            ..Entry::default()
        };
        if !phar.borrow().is_data {
            let mut p = phar.borrow_mut();
            if !p.is_temporary_alias && !p.own_alias().is_empty() {
                let alias = entry(ALIAS, p.own_alias());
                p.manifest.update(ALIAS, Rc::new(RefCell::new(alias)));
            } else {
                p.manifest.remove(ALIAS);
            }
            match user_stub.filter(|_| !is_default_stub) {
                Some(stub) => {
                    let end = end_of_stub(stub).ok_or_else(|| {
                        format!("illegal stub for tar-based phar \"{}\"", s(&fname))
                    })?;
                    let stub = entry(STUB, &[&stub[..end], b" ?>\r\n"].concat());
                    p.manifest.update(STUB, Rc::new(RefCell::new(stub)));
                }
                None => {
                    let mut stub = entry(STUB, NEWSTUB);
                    stub.compressed_filesize = stub.uncompressed_filesize;
                    if is_default_stub || !p.manifest.contains(STUB) {
                        p.manifest.update(STUB, Rc::new(RefCell::new(stub)));
                    }
                }
            }
        }
        let newfile = Stream::temp();
        if phar.borrow().metadata.has_data() {
            let mentry = metadata_entry(&mut phar.borrow_mut(), METADATA);
            set_metadata(&phar.borrow().metadata, &mentry)?;
        }
        setup_metadata(phar)?;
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
            self.write_tar_entry(phar, &e, &newfile).map_err(limited)?;
        }
        // executable archives have a signature, and those that are to
        if !phar.borrow().is_data || phar.borrow().sig_flags != 0 {
            let signature = self
                .create_signature(&mut phar.borrow_mut(), &newfile)
                .map_err(|why| {
                    format!("phar error: unable to write signature to tar-based phar: {why}")
                })?;
            let kind = phar.borrow().sig_flags;
            let mut e = entry(SIGNATURE, &sig::entry(kind, &signature));
            e.compressed_filesize = e.uncompressed_filesize;
            let e = Rc::new(RefCell::new(e));
            self.write_tar_entry(phar, &e, &newfile).map_err(limited)?;
        }
        newfile
            .append(&[0; 1024])
            .map_err(|_| "unable to create temporary file".to_string())?;
        self.finish_flush(&mut phar.borrow_mut(), newfile)?;
        Ok(true)
    }

    /// phar_tar_writeheaders_int
    fn write_tar_entry(
        &self,
        phar: &ArchiveRef,
        entry: &EntryRef,
        new: &Stream,
    ) -> Result<(), Why> {
        let fname = phar.borrow().fname.clone();
        phar.borrow_mut().add_virtual_dirs(&entry.borrow().filename);
        let refuse = |why: String| {
            Err(format!(
                "tar-based phar \"{}\" cannot be created, {why}",
                s(&fname)
            ))
        };
        let at = {
            let mut e = entry.borrow_mut();
            let name = &e.filename;
            let mut h = [0u8; 512];
            if name.len() > 100 {
                let end = name.len();
                let slash = name[end - 101..]
                    .iter()
                    .position(|&b| matches!(b, b'/' | 0));
                let boundary = slash
                    .map(|i| end - 101 + i)
                    .filter(|&i| end <= 256 && name[i] == b'/' && i <= 155);
                let Some(b) = boundary else {
                    return refuse(format!(
                        "filename \"{}\" is too long for tar file format",
                        s(name)
                    ));
                };
                h[345..345 + b].copy_from_slice(&name[..b]);
                h[..end - b - 1].copy_from_slice(&name[b + 1..]);
            } else {
                h[..name.len()].copy_from_slice(name);
            }
            put_octal(&mut h[100..108], u64::from(e.flags & 0o777), 7);
            put_octal(&mut h[124..136], u64::from(e.uncompressed_filesize), 11);
            put_octal(&mut h[136..148], u64::from(e.timestamp), 11);
            h[156] = e.tar_type;
            if let Some(link) = e.symlink.as_ref().map(|l| cstr(l)) {
                if link.len() >= 100 {
                    return refuse(format!("link \"{}\" is too long for format", s(link)));
                }
                h[157..157 + link.len()].copy_from_slice(link);
            }
            h[257..262].copy_from_slice(b"ustar");
            h[263..265].copy_from_slice(b"00");
            h[CHECKSUM].fill(b' ');
            e.crc32 = h.iter().map(|&b| u32::from(b)).sum();
            put_octal(&mut h[CHECKSUM], u64::from(e.crc32), 7);
            e.header_offset = new.len();
            if new.append(&h).is_err() {
                return refuse(format!(
                    "header for file \"{}\" could not be written",
                    s(&e.filename)
                ));
            }
            new.len()
        };
        let size = entry.borrow().uncompressed_filesize as usize;
        if size != 0 {
            self.open_entry_fp(phar, entry, false)?;
            let from = self.seek_efp(phar, entry, false);
            let file = self.get_efp(phar, entry, false);
            let unwritten = |why: &str| {
                refuse(format!(
                    "contents of file \"{}\" could not be written{why}",
                    s(&entry.borrow().filename)
                ))
            };
            let Some((file, from)) = file.zip(from) else {
                return unwritten(", seek failed");
            };
            let padding = [0; 512];
            let padding = &padding[..size.div_ceil(512) * 512 - size];
            if file.copy(from, size, new).is_err() || new.append(padding).is_err() {
                return unwritten("");
            }
        }
        let mut e = entry.borrow_mut();
        e.is_modified = false;
        if e.fp_type == FpType::Mod {
            e.fp = None;
        }
        e.fp_type = FpType::Fp;
        e.offset = at;
        e.offset_abs = at;
        Ok(())
    }
}

/// The entries with the names they have in the manifest.
pub(super) fn named(phar: &ArchiveRef) -> Vec<(Rc<[u8]>, EntryRef)> {
    let p = phar.borrow();
    p.manifest
        .iter()
        .map(|(name, e)| (name.clone(), e.clone()))
        .collect()
}

/// The entry `name`, for metadata, which there is from now on.
fn metadata_entry(phar: &mut Archive, name: &[u8]) -> EntryRef {
    if let Some(e) = phar.manifest.get(name) {
        return e.clone();
    }
    let e = Rc::new(RefCell::new(Entry {
        filename: name.to_vec(),
        tar_type: b'0',
        is_tar: true,
        ..Entry::default()
    }));
    phar.manifest.add(name, e.clone());
    e
}

/// phar_tar_setmetadata: `entry` has `metadata` for its contents.
fn set_metadata(metadata: &Meta, entry: &EntryRef) -> Result<(), Why> {
    let mut e = entry.borrow_mut();
    e.metadata = metadata.clone();
    let data = metadata.bytes();
    e.uncompressed_filesize = data.len() as u32;
    e.compressed_filesize = data.len() as u32;
    e.fp_type = FpType::Mod;
    e.is_modified = true;
    e.fp = Some(tmpfile_with(data));
    e.offset = 0;
    e.offset_abs = 0;
    Ok(())
}

/// phar_tar_setupmetadata of every entry, those too that are added here.
fn setup_metadata(phar: &ArchiveRef) -> Result<(), Why> {
    for (name, e) in named(phar) {
        let mut p = phar.borrow_mut();
        let filename = e.borrow().filename.clone();
        if filename.starts_with(b".phar/.metadata") {
            if filename == METADATA {
                set_metadata(&p.metadata, &e)?;
            } else if metadata_of(&filename).is_some_and(|of| !p.manifest.contains(of)) {
                // of an entry that is gone
                p.manifest.remove(&name);
            }
            continue;
        }
        if !e.borrow().is_modified {
            continue;
        }
        let lookfor = [b".phar/.metadata/", &filename[..], b"/.metadata.bin"].concat();
        if !e.borrow().metadata.has_data() {
            p.manifest.remove(&lookfor);
            continue;
        }
        let mentry = metadata_entry(&mut p, &lookfor);
        set_metadata(&e.borrow().metadata, &mentry)?;
    }
    Ok(())
}

/// The archive in the tar `src`, the file `path`, but for its place in the
/// maps; or php's error.
fn read(src: &Stream, path: &[u8]) -> Result<Archive, Why> {
    let shown_path = s(path);
    let corrupted =
        |what: &str| format!("phar error: \"{shown_path}\" is a corrupted tar file {what}");
    let truncated = || corrupted("(truncated)");
    let total = src.len();
    let Some(first) = src.read(0, 512) else {
        return Err(format!(
            "phar error: \"{shown_path}\" is not a tar file or is truncated"
        ));
    };
    let mut old = &first[257..262] != b"ustar";
    drop(first);
    let mut phar = Archive {
        is_tar: true,
        ..Archive::default()
    };
    let mut long_name: Option<Vec<u8>> = None;
    let mut pos = 0usize;
    // (a file that ends without the closing blocks is taken too)
    while pos != total || long_name.is_some() {
        let h = src.read(pos, 512).ok_or_else(truncated)?;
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
        let start = pos + 512;
        let next = start + size.div_ceil(512) * 512;
        if !old && matches!(typeflag, b'g' | b'x') {
            // pax headers
            if next > total {
                return Err(truncated());
            }
            pos = next;
            continue;
        }
        if cstr(&h[..100]) == SIGNATURE && (old || h[345] == 0) {
            let (kind, hash) = read_signature(src, pos, size, typeflag, path)?;
            phar.sig_flags = kind;
            phar.signature = Some(sig::hex(&hash));
            break;
        }
        if long_name.is_none() && typeflag == b'L' {
            if size == 0 || size > total {
                return Err(corrupted("(invalid entry size)"));
            }
            if next > total {
                return Err(truncated());
            }
            // (php's name has the NUL that ends it here)
            long_name = Some(cstr(&src.read(start, size).unwrap_or_default()).to_vec());
            pos = next;
            continue;
        }
        let name = long_name.take().unwrap_or_else(|| {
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
        });
        phar.add_virtual_dirs(&name);
        if stored != sum {
            return Err(corrupted(&format!(
                "(checksum mismatch of file \"{}\")",
                s(&name)
            )));
        }
        let mode = octal(&h[100..108]);
        let tar_type = match typeflag {
            0 if old && mode & 0o170000 == 0o040000 => b'5',
            0 if old => b'0',
            t => t,
        };
        let link = matches!(tar_type, b'1' | b'2').then(|| cstr(&h[157..257]).to_vec());
        if let Some(link) = link.as_ref().filter(|_| tar_type == b'1') {
            if !phar.manifest.contains(link) {
                return Err(corrupted(&format!(
                    "- hard link to non-existent file \"{}\"",
                    s(link)
                )));
            }
        }
        let mut e = Entry {
            uncompressed_filesize: size as u32,
            compressed_filesize: size as u32,
            timestamp: octal(&h[136..148]),
            flags: mode & 0o777,
            offset: start,
            offset_abs: start,
            symlink: link,
            tar_type,
            is_dir: tar_type == b'5',
            is_tar: true,
            is_crc_checked: true,
            filename: name.clone(),
            ..Entry::default()
        };
        e.set_inode(b"");
        let entry = Rc::new(RefCell::new(e));
        phar.manifest.update(&name, entry.clone());
        if name.starts_with(b".phar/.metadata") {
            let data = src.read(start, size);
            if !data.is_some_and(|data| phar.process_metadata(&entry, &data)) {
                return Err(format!(
                    "phar error: tar-based phar \"{shown_path}\" has invalid metadata in magic file \"{}\"",
                    s(&name)
                ));
            }
        }
        if name == ALIAS && phar.alias.is_none() {
            // (one that is too long is not read)
            let body = src.read(start, size.min(512));
            check_alias(body.as_deref(), size, &shown_path)?;
            phar.alias = body;
        }
        // phar_tar_type_has_data (what follows the header of a type without
        // data is the next one)
        let has_data = !matches!(typeflag, b'1'..=b'6');
        if has_data && next > total {
            return Err(truncated());
        }
        pos = if has_data { next } else { start };
    }
    phar.is_data = !phar.manifest.contains(STUB);
    if !phar.is_data && super::ini_flag(b"phar.require_hash") && phar.signature.is_none() {
        return Err(format!(
            "tar-based phar \"{shown_path}\" does not have a signature"
        ));
    }
    Ok(phar)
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
            s(&alias)
        ));
    }
    Ok(())
}

/// The signature in the entry whose header is at `pos`: it signs everything
/// before that header, and is the last entry.
fn read_signature(
    src: &Stream,
    pos: usize,
    size: usize,
    typeflag: u8,
    path: &[u8],
) -> Result<(u32, Vec<u8>), String> {
    let name = s(path);
    if size > 511 {
        return Err(format!(
            "phar error: tar-based phar \"{name}\" has signature that is larger than 511 bytes, cannot process"
        ));
    }
    let body = pos + 512;
    let Some(sig) = src.read(body, size).filter(|sig| sig.len() > 8) else {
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
    match src.read(next, 512) {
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
