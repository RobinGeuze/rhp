//! util.c: the entries of an archive, and what their contents are read from
//! and written to.

use std::cell::RefCell;
use std::rc::Rc;

use super::model::{limited, s, ArchiveRef, Entry, EntryData, EntryRef, FpType, Phar, Why};
use super::path::{fix_filepath_in, is_magic, path_check};
use super::source::{self, Fp, Stream};
use super::{COMPRESSED, COMPRESSED_BZ2, COMPRESSED_GZ};
use crate::zend::virtual_cwd::expand_filepath;
use crate::Host;

/// What an entry of a mode is opened for (phar_get_entry_data).
#[derive(Clone, Copy)]
pub(super) struct Open {
    write: bool,
    append: bool,
    create: bool,
    trunc: bool,
}

impl Open {
    pub fn mode(mode: &[u8]) -> Open {
        let first = mode.first().copied().unwrap_or(b'r');
        Open {
            write: first != b'r' || mode.get(1) == Some(&b'+'),
            append: first == b'a',
            create: first != b'r',
            trunc: first == b'w',
        }
    }
}

/// `allow_dir` of phar_get_entry_info_dir: no directory, one of the archive
/// or one that others are in, or only a directory.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dir {
    No,
    Any,
    Only,
}

impl Phar {
    /// phar_get_link_location. (php takes the last segment off the entry's
    /// own name here.)
    fn link_location(entry: &EntryRef) -> Option<Vec<u8>> {
        let mut e = entry.borrow_mut();
        let link = e.symlink.clone()?;
        if let Some(rest) = link.strip_prefix(b"/") {
            return Some(rest.to_vec());
        }
        let Some(at) = e.filename.iter().rposition(|&b| b == b'/') else {
            return Some(link);
        };
        e.filename.truncate(at);
        Some([&e.filename, &b"/"[..], &link].concat())
    }

    /// phar_follow_one_link
    fn follow_one_link(phar: &ArchiveRef, entry: &EntryRef) -> Option<EntryRef> {
        let link = Self::link_location(entry)?;
        let name = entry.borrow().symlink.clone()?;
        let p = phar.borrow();
        p.manifest
            .get(&name)
            .or_else(|| p.manifest.get(&link))
            .cloned()
    }

    /// phar_get_link_source: the entry `entry` leads to; none for a link to
    /// nothing or in a circle.
    pub(super) fn link_source(&self, phar: &ArchiveRef, entry: &EntryRef) -> Option<EntryRef> {
        let ends = |e: &EntryRef| e.borrow().symlink.is_none();
        if ends(entry) {
            return Some(entry.clone());
        }
        let (mut slow, mut fast) = (entry.clone(), entry.clone());
        loop {
            for _ in 0..2 {
                fast = Self::follow_one_link(phar, &fast)?;
                if ends(&fast) {
                    return Some(fast);
                }
            }
            slow = Self::follow_one_link(phar, &slow)?;
            if Rc::ptr_eq(&slow, &fast) {
                return None;
            }
        }
    }

    /// The other entry that `entry` is a link to.
    fn followed(&self, phar: &ArchiveRef, entry: &EntryRef) -> Option<EntryRef> {
        entry.borrow().symlink.as_ref()?;
        let link = self.link_source(phar, entry)?;
        (!Rc::ptr_eq(&link, entry)).then_some(link)
    }

    /// The file behind a mounted entry.
    fn open_mounted(&self, tmp: &[u8]) -> Option<Fp> {
        if tmp.starts_with(b"phar://") {
            return self.contents_of(tmp);
        }
        crate::main::fopen_wrappers::check_queued(tmp, true).then(|| Stream::open(tmp))?
    }

    /// phar_get_efp: what the contents of an entry are read from.
    pub(super) fn get_efp(
        &self,
        phar: &ArchiveRef,
        entry: &EntryRef,
        follow_links: bool,
    ) -> Option<Fp> {
        if follow_links {
            if let Some(link) = self.followed(phar, entry) {
                return self.get_efp(phar, &link, true);
            }
        }
        let kind = entry.borrow().fp_type;
        match kind {
            // (closed when nothing used the archive)
            FpType::Fp => self.archive_fp(phar),
            FpType::Ufp => phar.borrow().ufp.clone(),
            FpType::Mod => entry.borrow().fp.clone(),
            FpType::Tmp => {
                self.open_tmp(entry);
                entry.borrow().fp.clone()
            }
        }
    }

    fn open_tmp(&self, entry: &EntryRef) {
        let tmp = match &*entry.borrow() {
            Entry {
                fp: None,
                tmp: Some(tmp),
                ..
            } => tmp.clone(),
            _ => return,
        };
        let fp = self.open_mounted(&tmp);
        entry.borrow_mut().fp = fp;
    }

    /// phar_seek_efp to the start of an entry: where that is.
    pub(super) fn seek_efp(
        &self,
        phar: &ArchiveRef,
        entry: &EntryRef,
        follow_links: bool,
    ) -> Option<usize> {
        self.get_efp(phar, entry, follow_links)?;
        let link = match follow_links {
            true => self.link_source(phar, entry),
            false => None,
        };
        let e = link.as_ref().unwrap_or(entry).borrow();
        Some(if e.is_dir { 0 } else { e.offset })
    }

    /// phar_mount_entry: `filename`, a file or a URL, is the entry `path`
    /// from now on.
    pub(super) fn mount_entry(&self, phar: &ArchiveRef, filename: &[u8], path: &[u8]) -> bool {
        let Ok(path) = path_check(path) else {
            return false;
        };
        if is_magic(path) {
            return false;
        }
        let is_phar = filename.len() > 7 && filename.starts_with(b"phar://");
        let tmp = match is_phar {
            true => filename.to_vec(),
            false => expand_filepath(filename),
        };
        if !is_phar && !crate::main::fopen_wrappers::check_queued(&tmp, true) {
            return false;
        }
        let Some(st) = self.stat_path(&tmp) else {
            return false;
        };
        let mut p = phar.borrow_mut();
        if st.is_dir && !p.mounted_dirs.add(path, ()) {
            return false;
        }
        let size = if st.is_dir { 0 } else { st.size as u32 };
        let entry = Entry {
            filename: path.to_vec(),
            tmp: Some(tmp),
            is_mounted: true,
            is_crc_checked: true,
            fp_type: FpType::Tmp,
            is_dir: st.is_dir,
            uncompressed_filesize: size,
            compressed_filesize: size,
            flags: st.mode,
            ..Entry::default()
        };
        p.manifest.add(path, Rc::new(RefCell::new(entry)))
    }

    /// phar_create_writeable_entry: an empty entry in place of `entry`.
    fn create_writeable(&self, phar: &ArchiveRef, entry: &EntryRef) {
        let mut e = entry.borrow_mut();
        if let (FpType::Mod, Some(fp)) = (e.fp_type, &e.fp) {
            fp.clear();
        } else {
            e.unlink();
            e.fp = Some(Stream::temp());
        }
        e.old_flags = e.flags;
        e.is_modified = true;
        e.uncompressed_filesize = 0;
        e.compressed_filesize = 0;
        e.crc32 = 0;
        e.flags = 0o666;
        e.fp_type = FpType::Mod;
        e.offset = 0;
        phar.borrow_mut().is_modified = true;
    }

    /// The contents of `source` (of what it links to), as `phar` has them,
    /// in a temporary file.
    fn copied(&self, phar: &ArchiveRef, source: &EntryRef) -> Option<Fp> {
        let fp = Stream::temp();
        let at = self.seek_efp(phar, source, true);
        let link = self.link_source(phar, source);
        let link = link.as_ref().unwrap_or(source);
        let from = self.get_efp(phar, link, false)?;
        let size = link.borrow().uncompressed_filesize as usize;
        from.copy(at?, size, &fp).ok()?;
        Some(fp)
    }

    /// phar_separate_entry_fp: gives `entry` a file of its own to write to.
    pub(super) fn separate_entry_fp(&self, phar: &ArchiveRef, entry: &EntryRef) -> Result<(), Why> {
        self.open_entry_fp(phar, entry, true)?;
        if entry.borrow().fp_type == FpType::Mod {
            return Ok(());
        }
        let fp = self.copied(phar, entry).ok_or_else(|| {
            limited(format!(
                "phar error: cannot separate entry file \"{}\" contents in phar archive \"{}\" for write access",
                s(&entry.borrow().filename),
                s(&phar.borrow().fname)
            ))
        })?;
        let mut e = entry.borrow_mut();
        e.unlink();
        e.offset = 0;
        e.fp = Some(fp);
        e.fp_type = FpType::Mod;
        e.is_modified = true;
        Ok(())
    }

    /// phar_get_entry_data: the entry `path` of the open archive `fname`
    /// for `mode`; none where one may be created that is not there.
    pub(super) fn get_entry_data(
        &self,
        fname: &[u8],
        path: &[u8],
        mode: Open,
        dir: Dir,
        security: bool,
    ) -> Result<Option<EntryData>, Why> {
        let phar = self.get_archive(fname, None)?;
        let fail = |what: &str| {
            Err(limited(format!(
                "phar error: file \"{}\" in phar \"{}\" {what}",
                s(path),
                s(fname)
            )))
        };
        let writable = !self.readonly() || phar.borrow().is_data;
        if mode.write && !writable {
            return fail("cannot be opened for writing, disabled by ini setting");
        }
        if path.is_empty() {
            return fail("must not be empty");
        }
        let entry = match self.entry_info(&phar, path, dir, security) {
            Ok(entry) => entry,
            Err(_) if mode.create && writable => return Ok(None),
            Err(why) => return Err(why),
        };
        if entry.borrow().is_modified && !mode.write {
            return fail("cannot be opened for reading, writable file pointers are open");
        }
        if entry.borrow().fp_refcount != 0 && mode.write {
            return fail("cannot be opened for writing, readable file pointers are open");
        }
        if entry.borrow().is_deleted {
            if !mode.create {
                return Err(Why::new());
            }
            entry.borrow_mut().is_deleted = false;
        }
        let mut data = EntryData {
            phar: phar.clone(),
            fp: None,
            position: 0,
            zero: 0,
            entry: entry.clone(),
        };
        if !entry.borrow().is_dir {
            let kind = entry.borrow().fp_type;
            match kind {
                FpType::Mod if mode.trunc => self.create_writeable(&phar, &entry),
                FpType::Mod => {}
                _ if mode.write => {
                    entry.borrow_mut().unlink();
                    match mode.trunc {
                        true => self.create_writeable(&phar, &entry),
                        false => self.separate_entry_fp(&phar, &entry)?,
                    }
                }
                _ => self.open_entry_fp(&phar, &entry, true)?,
            }
            data.fp = self.get_efp(&phar, &entry, true);
            let link = self.link_source(&phar, &entry).ok_or_else(Why::new)?;
            data.zero = link.borrow().offset;
        }
        entry.borrow_mut().fp_refcount += 1;
        phar.borrow_mut().refcount += 1;
        let _ = mode.append;
        Ok(Some(data))
    }

    /// phar_get_or_create_entry_data
    pub(super) fn get_or_create_entry_data(
        &self,
        fname: &[u8],
        path: &[u8],
        mode: Open,
        dir: Dir,
        security: bool,
        timestamp: u32,
    ) -> Result<EntryData, Why> {
        let phar = self.get_archive(fname, None)?;
        if let Some(data) = self.get_entry_data(fname, path, mode, dir, security)? {
            return Ok(data);
        }
        let name = path_check(path)
            .map_err(|why| format!("phar error: invalid path \"{}\" contains {why}", s(path)))?;
        // (the slash at the end may have been cut off with the query)
        let name = match path.ends_with(b"/") {
            true => &name[..name.len().saturating_sub(1)],
            false => name,
        };
        let is_dir = dir == Dir::Only;
        let flags = if is_dir { 0o777 } else { 0o666 };
        let fp = Stream::temp();
        let mut p = phar.borrow_mut();
        p.add_virtual_dirs(name);
        let entry = Entry {
            fp_type: FpType::Mod,
            fp: Some(fp.clone()),
            fp_refcount: 1,
            is_dir,
            flags,
            old_flags: flags,
            is_modified: true,
            timestamp,
            is_crc_checked: true,
            filename: name.to_vec(),
            is_zip: p.is_zip,
            is_tar: p.is_tar,
            tar_type: match (p.is_tar, is_dir) {
                (false, _) => 0,
                (_, true) => b'5',
                _ => b'0',
            },
            ..Entry::default()
        };
        let entry = Rc::new(RefCell::new(entry));
        if !p.manifest.add(name, entry.clone()) {
            return Err(format!(
                "phar error: unable to add new entry \"{}\" to phar \"{}\"",
                s(name),
                s(&p.fname)
            ));
        }
        p.refcount += 1;
        drop(p);
        Ok(EntryData {
            phar,
            fp: Some(fp),
            position: 0,
            zero: 0,
            entry,
        })
    }

    /// phar_open_archive_fp
    pub(super) fn archive_fp(&self, phar: &ArchiveRef) -> Option<Fp> {
        if let Some(fp) = &phar.borrow().fp {
            return Some(fp.clone());
        }
        let fname = phar.borrow().fname.clone();
        if !crate::main::fopen_wrappers::check_queued(&fname, true) {
            return None;
        }
        let fp = Stream::open(&fname)?;
        phar.borrow_mut().fp = Some(fp.clone());
        Some(fp)
    }

    /// phar_copy_entry_fp: `dest`, that is in no manifest, gets the contents
    /// of `source`.
    pub(super) fn copy_entry_fp(
        &self,
        phar: &ArchiveRef,
        source: &EntryRef,
        dest: &mut Entry,
    ) -> Result<(), Why> {
        self.open_entry_fp(phar, source, true)?;
        dest.unlink();
        dest.fp_type = FpType::Mod;
        dest.offset = 0;
        dest.is_modified = true;
        let fp = self.copied(phar, source);
        if fp.is_none() {
            dest.fp_type = FpType::Fp;
            return Err(limited(format!(
                "phar error: unable to copy contents of file \"{}\" to \"{}\" in phar archive \"{}\"",
                s(&source.borrow().filename),
                s(&dest.filename),
                s(&phar.borrow().fname)
            )));
        }
        dest.fp = fp;
        Ok(())
    }

    /// phar_open_entry_fp: makes sure that the contents of `entry` can be
    /// read, unpacking them if they are compressed.
    pub(super) fn open_entry_fp(
        &self,
        phar: &ArchiveRef,
        entry: &EntryRef,
        follow_links: bool,
    ) -> Result<(), Why> {
        if follow_links {
            if let Some(link) = self.followed(phar, entry) {
                return self.open_entry_fp(phar, &link, true);
            }
        }
        if entry.borrow().is_modified {
            return Ok(());
        }
        let kind = entry.borrow().fp_type;
        match kind {
            FpType::Fp => {}
            FpType::Tmp => {
                self.open_tmp(entry);
                return Ok(());
            }
            _ => return Ok(()),
        }
        let fname = phar.borrow().fname.clone();
        let fp = self.archive_fp(phar).ok_or_else(|| {
            limited(format!(
                "phar error: Cannot open phar archive \"{}\" for reading",
                s(&fname)
            ))
        })?;
        let (flags, old_flags, crc32) = {
            let e = entry.borrow();
            (e.flags, e.old_flags, e.crc32)
        };
        self.check_local_header(phar, entry)?;
        if (old_flags != 0 && old_flags & COMPRESSED == 0) || flags & COMPRESSED == 0 {
            return Ok(());
        }
        let mut e = entry.borrow_mut();
        let corrupt = |name: &[u8]| {
            limited(format!(
                "phar error: internal corruption of phar \"{}\" (actual filesize mismatch on file \"{}\")",
                s(&fname),
                s(name)
            ))
        };
        let comp = match e.flags & COMPRESSED {
            COMPRESSED_GZ => COMPRESSED_GZ,
            COMPRESSED_BZ2 => COMPRESSED_BZ2,
            _ => return Err(limited(format!(
                "phar error: unable to read phar \"{}\" (file \"{}\" is compressed with an unknown compression algorithm)",
                s(&fname),
                s(&e.filename)
            ))),
        };
        let ufp = phar
            .borrow_mut()
            .ufp
            .get_or_insert_with(Stream::temp)
            .clone();
        let at = ufp.len();
        if e.uncompressed_filesize != 0 {
            let len = e.compressed_filesize as usize;
            if !source::inflate(&fp, e.offset, len, comp, false, &ufp) {
                return Err(corrupt(&e.filename));
            }
        }
        if ufp.len() - at != e.uncompressed_filesize as usize {
            return Err(corrupt(&e.filename));
        }
        e.old_flags = e.flags;
        e.fp_type = FpType::Ufp;
        e.offset = at;
        check_crc32(&ufp, at, &mut e, crc32, &fname)
    }

    /// phar_postprocess_file, `process_zip` 1: the local header of an entry
    /// of a zip archive, which tells where its contents are.
    fn check_local_header(&self, phar: &ArchiveRef, entry: &EntryRef) -> Result<(), Why> {
        if !entry.borrow().is_zip {
            return Ok(());
        }
        let fp = self.archive_fp(phar);
        let p = phar.borrow();
        let mut e = entry.borrow_mut();
        let fp = fp.ok_or_else(|| {
            format!(
                "phar error: unable to open zip-based phar archive \"{}\" to verify local file header for file \"{}\"",
                s(&p.fname),
                s(&e.filename)
            )
        })?;
        let at = super::zip::check_local(&fp, &p.fname, &e)?;
        e.offset = at;
        e.offset_abs = at;
        Ok(())
    }

    /// phar_postprocess_file, `process_zip` 0 or 2: the crc32 of an entry
    /// that was opened.
    pub(super) fn check_opened(
        &self,
        data: &mut EntryData,
        crc32: u32,
        zip: bool,
    ) -> Result<(), Why> {
        if zip && data.entry.borrow().is_zip {
            self.check_local_header(&data.phar, &data.entry)?;
            let at = data.entry.borrow().offset_abs;
            if data.zero != 0 {
                data.zero = at;
            }
        }
        let fname = data.phar.borrow().fname.clone();
        let none = Stream::temp();
        let fp = data.fp.as_ref().unwrap_or(&none);
        check_crc32(fp, data.zero, &mut data.entry.borrow_mut(), crc32, &fname)
    }

    /// phar_open_jit
    pub(super) fn open_jit(&self, phar: &ArchiveRef, entry: &EntryRef) -> Result<usize, Why> {
        self.open_entry_fp(phar, entry, true)?;
        self.seek_efp(phar, entry, true).ok_or_else(|| {
            limited(format!(
                "phar error: cannot seek to start of file \"{}\" in phar \"{}\"",
                s(&entry.borrow().filename),
                s(&phar.borrow().fname)
            ))
        })
    }

    /// phar_get_entry_info_dir: the entry `path`; one that is made up for a
    /// directory that others are in. `security`: not those in `.phar`.
    pub(super) fn entry_info(
        &self,
        phar: &ArchiveRef,
        path: &[u8],
        dir: Dir,
        security: bool,
    ) -> Result<EntryRef, Why> {
        const MAGIC: &str =
            "phar error: cannot directly access magic \".phar\" directory or files within it";
        if security && is_magic(path) {
            return Err(MAGIC.to_string());
        }
        if path.is_empty() && dir == Dir::No {
            return Err("phar error: invalid path \"\" must not be empty".to_string());
        }
        let mut name = path_check(path).map_err(|why| {
            limited(format!(
                "phar error: invalid path \"{}\" contains {why}",
                s(path)
            ))
        })?;
        // (messages have the query too)
        let shown = s(path.strip_prefix(b"/").unwrap_or(path));
        let is_directory = || limited(format!("phar error: path \"{shown}\" is a directory"));
        let no_directory = || {
            limited(format!(
                "phar error: path \"{shown}\" exists and is not a directory"
            ))
        };
        if path.ends_with(b"/") {
            if name.len() <= 1 {
                return Err(Why::new());
            }
            name = &name[..name.len() - 1];
        }
        let known = phar.borrow().manifest.get(name).cloned();
        if let Some(entry) = known {
            let e = entry.borrow();
            if e.is_deleted {
                return Err(Why::new());
            }
            if e.is_dir && dir == Dir::No {
                return Err(is_directory());
            }
            if !e.is_dir && dir == Dir::Only {
                return Err(no_directory());
            }
            drop(e);
            return Ok(entry);
        }
        if dir != Dir::No && phar.borrow().virtual_dirs.contains(name) {
            return Ok(Rc::new(RefCell::new(Entry {
                is_temp_dir: true,
                is_dir: true,
                filename: name.to_vec(),
                ..Entry::default()
            })));
        }
        // a file in a mounted directory is mounted as it is asked for
        let mount = {
            let p = phar.borrow();
            let found = p
                .mounted_dirs
                .iter()
                .find(|(key, _)| key.len() < name.len() && name.starts_with(key));
            found.and_then(|(key, _)| {
                let tmp = p.manifest.get(key)?.borrow().tmp.clone()?;
                Some([&tmp[..], &path_tail(path, key.len())].concat())
            })
        };
        let test = mount.ok_or_else(Why::new)?;
        let st = self.stat_path(&test).ok_or_else(Why::new)?;
        if st.is_dir && dir == Dir::No {
            return Err(is_directory());
        }
        if !st.is_dir && dir != Dir::No {
            return Err(no_directory());
        }
        let exists = |what: &str| {
            limited(format!(
                "phar error: path \"{shown}\" exists as file \"{}\" and could not be {what}",
                s(&test)
            ))
        };
        if !self.mount_entry(phar, &test, name) {
            return Err(exists("mounted"));
        }
        let entry = phar.borrow().manifest.get(name).cloned();
        entry.ok_or_else(|| exists("retrieved after being mounted"))
    }

    /// phar_find_in_include_path: where a file that runs from an archive
    /// finds `name` in it.
    pub(super) fn find_in_include_path(&self, host: &mut dyn Host, name: &[u8]) -> Option<Vec<u8>> {
        let cwd = self.cwd.borrow().clone()??;
        let file = host.executing_file()?;
        if !file.get(..7)?.eq_ignore_ascii_case(b"phar://") {
            return None;
        }
        let (arch, _) = self.split_fname(&file, 1, 0).ok()?;
        if name.starts_with(b".") {
            let phar = self.get_archive(&arch, None).ok()?;
            let test = fix_filepath_in(name, &cwd);
            let test = test.strip_prefix(b"/").unwrap_or(&test);
            if phar.borrow().manifest.contains(test) {
                return Some([b"phar://", &arch[..], b"/", test].concat());
            }
        }
        let ini = host.ini_get(b"include_path").unwrap_or_default();
        let path = [b"phar://", &arch[..], b"/", &cwd, b":", &ini].concat();
        crate::ext::standard::file::resolve_path(host, name, &path)
    }
}

/// `path + len`, of the path that phar_path_check left.
fn path_tail(path: &[u8], len: usize) -> Vec<u8> {
    let path = path.strip_prefix(b"/").unwrap_or(path);
    path.get(len..).unwrap_or_default().to_vec()
}

fn check_crc32(fp: &Stream, at: usize, e: &mut Entry, crc32: u32, fname: &[u8]) -> Result<(), Why> {
    let size = e.uncompressed_filesize as usize;
    if at + size <= fp.len() && fp.crc32(at, size) == crc32 {
        e.is_crc_checked = true;
        return Ok(());
    }
    Err(format!(
        "phar error: internal corruption of phar \"{}\" (crc32 mismatch on file \"{}\")",
        s(fname),
        s(&e.filename)
    ))
}
