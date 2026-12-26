//! stream.c and dirstream.c: the `phar://` wrapper.

use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, Value};

use super::model::{
    cstr, s, tmpfile_with, Archive, ArchiveRef, Entry, EntryData, EntryRef, FpType, Meta, Phar,
    Table,
};
use super::native::now;
use super::path::{is_magic, path_check};
use super::source::{raw, shown, Fp};
use super::tar::STUB;
use super::util::{Dir, Open};
use super::COMPRESSED;
use crate::main::streams::ops::{OpsStream, StreamOps};
use crate::main::streams::stream_errors::{self, Code, StreamError, OF_STREAM};
use crate::main::streams::{note_wrapper_error, plain_wrapper, StatInfo, StreamWrapper};
use crate::{Host, Thrown};

/// php_stream_wrapper_log_warn: what went wrong, the last thing last. An
/// empty text is no warning.
type Log = Vec<(Code, String)>;

/// Whether phar_parse_url opens the archive for writing.
fn writes(mode: &[u8]) -> bool {
    mode.first() == Some(&b'w') || mode.starts_with(b"r+")
}

/// The errors of an open, for "Failed to open stream".
fn note(log: Log) {
    let log: Vec<String> = log
        .into_iter()
        .map(|(_, why)| why)
        .filter(|why| !why.is_empty())
        .collect();
    if !log.is_empty() {
        note_wrapper_error(String::from_utf8_lossy(&raw(&log.join("\n"))));
    }
}

impl Phar {
    /// phar_parse_url: the archive, which is opened, and the entry, that
    /// begins with a `/`.
    fn parse_url(&self, url: &[u8], mode: &[u8], log: &mut Log) -> Option<(Vec<u8>, Vec<u8>)> {
        self.sync();
        let name = url.get(7..)?;
        if mode.first() == Some(&b'a') {
            let why = "phar error: open mode append not supported";
            log.push((Code::ModeNotSupported, why.to_string()));
            return None;
        }
        let for_create = if mode.first() == Some(&b'w') { 2 } else { 0 };
        let (arch, entry) = match self.split_fname(url, 2, for_create) {
            Ok(split) => split,
            Err(false) => {
                log.push((Code::InvalidPath, format!("phar error: no directory in \"{}\", must have at least phar://{}/ for root directory (always use full path to a new phar)", s(url), s(name))));
                return None;
            }
            Err(true) => {
                let why = format!(
                    "phar error: invalid url or non-existent phar \"{}\"",
                    s(url)
                );
                log.push((Code::InvalidUrl, why));
                return None;
            }
        };
        let (code, opened) = if writes(mode) {
            if self.is_readonly(self.by_name(&arch)) {
                log.push((
                    Code::Readonly,
                    "phar error: write operations disabled by the php.ini setting phar.readonly"
                        .to_string(),
                ));
                return None;
            }
            (Code::OpenFailed, self.open_or_create(&arch, None, false))
        } else {
            (Code::NotFound, self.open_filename(&arch, None, false))
        };
        match opened {
            Ok(_) => Some((arch, entry)),
            Err(why) => {
                log.push((code, why));
                None
            }
        }
    }

    /// `zend_hash_find_ptr(&PHAR_G(phar_fname_map), arch)`
    fn by_name(&self, arch: &[u8]) -> Option<ArchiveRef> {
        self.fname_map.borrow().get(arch).cloned()
    }

    /// `PHAR_G(readonly) && (!phar || !phar->is_data)`
    fn is_readonly(&self, phar: Option<ArchiveRef>) -> bool {
        self.readonly() && phar.is_none_or(|p| !p.borrow().is_data)
    }

    /// phar_wrapper_open_url. `options`: the context's `phar` ones.
    fn open_url(
        &self,
        host: Option<&mut dyn Host>,
        url: &[u8],
        mode: &[u8],
        ctx: &Value,
        log: &mut Log,
    ) -> Result<Option<EntryData>, Thrown> {
        let Some((arch, entry)) = self.parse_url(url, mode, log) else {
            return Ok(None);
        };
        let file = &entry[1..];
        if writes(mode) {
            let mode = Open::mode(mode);
            let made = self.get_or_create_entry_data(&arch, file, mode, Dir::No, true, now());
            let data = match made {
                Ok(data) => data,
                Err(why) => {
                    let why = match why.is_empty() {
                        true => format!(
                            "phar error: file \"{}\" could not be created in phar \"{}\"",
                            s(file),
                            s(&arch)
                        ),
                        false => why,
                    };
                    log.push((Code::CreateFailed, why));
                    return Ok(None);
                }
            };
            if let Some(host) = host {
                if let Err(e) = context_options(host, ctx, &data) {
                    self.entry_delref(data);
                    return Err(e);
                }
            }
            return Ok(Some(data));
        }
        // read-only access is allowed to magic files in .phar directory
        let found = self.get_entry_data(&arch, file, Open::mode(b"r"), Dir::No, false);
        let mut data = match found {
            Ok(Some(data)) => data,
            Ok(None) => return Ok(None),
            Err(why) => {
                let why = match why.is_empty() {
                    true => format!(
                        "phar error: \"{}\" is not a file in phar \"{}\"",
                        s(file),
                        s(&arch)
                    ),
                    false => why,
                };
                log.push((Code::NotFound, why));
                return Ok(None);
            }
        };
        let (checked, crc32) = {
            let e = data.entry.borrow();
            (e.is_crc_checked, e.crc32)
        };
        if !checked {
            if let Err(why) = self.check_opened(&mut data, crc32, true) {
                log.push((Code::ArchivingFailed, why));
                self.entry_delref(data);
                return Ok(None);
            }
        }
        Ok(Some(data))
    }

    /// The contents of a `phar://` URL, for an entry that it is mounted as.
    pub(super) fn contents_of(&self, url: &[u8]) -> Option<Fp> {
        let opened = self.open_url(None, url, b"rb", &Value::Null, &mut Log::new());
        let opened = opened.ok()??;
        let contents = whole(&opened);
        self.entry_delref(opened);
        Some(tmpfile_with(&contents))
    }

    /// The stub at a `phar://` URL that is compiled in place of its archive;
    /// it stays open if it is the main script.
    pub(super) fn stub_of(&self, url: &[u8], main: bool) -> Option<Vec<u8>> {
        let opened = self.open_url(None, url, b"rb", &Value::Null, &mut Log::new());
        let opened = opened.ok()??;
        let contents = whole(&opened);
        if main {
            *self.main_stub.borrow_mut() = Some(opened);
        } else {
            self.entry_delref(opened);
        }
        Some(contents)
    }

    /// phar_wrapper_stat
    pub(super) fn url_stat(&self, url: &[u8]) -> Option<StatInfo> {
        let (arch, entry) = self.parse_url(url, b"r", &mut Log::new())?;
        let phar = self.get_archive(&arch, None).ok()?;
        let file = &entry[1..];
        let found = {
            let p = phar.borrow();
            if file.is_empty() {
                return Some(stat(&p, None));
            }
            if let Some(e) = p.manifest.get(file) {
                return Some(stat(&p, Some(&e.borrow())));
            }
            if p.virtual_dirs.contains(file) {
                return Some(stat(&p, None));
            }
            let mounted = p
                .mounted_dirs
                .iter()
                .filter(|(dir, _)| dir.len() < file.len() && file.starts_with(dir));
            let mounted = mounted.map(|(dir, _)| {
                let tmp = p.manifest.get(dir)?.borrow().tmp.clone()?;
                Some([&tmp[..], &file[dir.len()..]].concat())
            });
            mounted.collect::<Vec<_>>()
        };
        for test in found {
            let test = test?;
            if self.stat_path(&test).is_none() {
                continue;
            }
            // mount the file/directory just in time
            if !self.mount_entry(&phar, &test, file) {
                return None;
            }
            let p = phar.borrow();
            let e = p.manifest.get(file)?;
            return Some(stat(&p, Some(&e.borrow())));
        }
        None
    }

    /// The archive and entry an include of `url` is of, for php's name of
    /// it.
    fn resolved(&self, url: &[u8]) -> Option<(ArchiveRef, Vec<u8>)> {
        let (arch, entry) = self.parse_url(url, b"r", &mut Log::new())?;
        let phar = self.get_archive(&arch, None).ok()?;
        let name = path_check(&entry[1..]).ok()?.to_vec();
        Some((phar, name))
    }

    /// phar_wrapper_open_url for an include: the first file that runs from
    /// an archive (its stub does not count) sets the directory that names
    /// are looked up in.
    pub(super) fn included(&self, url: &[u8]) {
        if self.cwd.borrow().is_some() {
            return;
        }
        if let Some((phar, entry)) = self.resolved(url) {
            let p = phar.borrow();
            if !(p.is_tar || p.is_zip) || entry != STUB {
                let dir = entry.iter().rposition(|&b| b == b'/');
                *self.cwd.borrow_mut() = Some(dir.map(|i| entry[..i].to_vec()));
            }
        }
    }

    /// phar_wrapper_unlink
    fn unlink(&self, url: &[u8], log: &mut Log) -> bool {
        let Some((arch, entry)) = self.parse_url(url, b"rb", log) else {
            log.push((Code::UnlinkFailed, "phar error: unlink failed".to_string()));
            return false;
        };
        if self.is_readonly(self.by_name(&arch)) {
            log.push((
                Code::Readonly,
                "phar error: write operations disabled by the php.ini setting phar.readonly"
                    .to_string(),
            ));
            return false;
        }
        let file = &entry[1..];
        let data = match self.get_entry_data(&arch, file, Open::mode(b"r"), Dir::No, true) {
            Ok(Some(data)) => data,
            Ok(None) => return false,
            Err(why) => {
                log.push(match why.is_empty() {
                    true => (
                        Code::NotFound,
                        format!("unlink of \"{}\" failed, file does not exist", s(url)),
                    ),
                    false => (
                        Code::UnlinkFailed,
                        format!("unlink of \"{}\" failed: {why}", s(url)),
                    ),
                });
                return false;
            }
        };
        if data.entry.borrow().fp_refcount > 1 {
            log.push((
                Code::UnlinkFailed,
                format!(
                    "phar error: \"{}\" in phar \"{}\", has open file pointers, cannot unlink",
                    s(file),
                    s(&arch)
                ),
            ));
            self.entry_delref(data);
            return false;
        }
        if let Err(why) = self.entry_remove(data) {
            log.push((Code::UnlinkFailed, why));
        }
        true
    }

    /// phar_entry_remove
    pub(super) fn entry_remove(&self, data: EntryData) -> Result<(), String> {
        let phar = data.phar.clone();
        let (alone, name) = {
            let e = data.entry.borrow();
            (
                e.fp_refcount < 2 && e.fileinfo_lock_count == 0,
                e.filename.clone(),
            )
        };
        if alone {
            phar.borrow_mut().manifest.remove(&name);
            phar.borrow_mut().refcount -= 1;
        } else {
            {
                let mut e = data.entry.borrow_mut();
                e.is_deleted = true;
                e.fp = None;
            }
            self.entry_delref(data);
        }
        if !phar.borrow().donotflush {
            self.flush(&phar)?;
        }
        Ok(())
    }

    /// phar_wrapper_rename
    fn rename(&self, from: &[u8], to: &[u8], log: &mut Log) -> bool {
        let refuse = |log: &mut Log, code: Code, why: &str| {
            let (from, to) = (s(from), s(to));
            log.push((
                code,
                format!("phar error: cannot rename \"{from}\" to \"{to}\"{why}"),
            ));
            false
        };
        let mut found = Vec::new();
        for url in [from, to] {
            let Some((arch, entry)) = self.parse_url(url, b"wb", &mut Log::new()) else {
                let why = format!(": invalid or non-writable url \"{}\"", s(url));
                return refuse(log, Code::InvalidUrl, &why);
            };
            if self.is_readonly(self.get_archive(&arch, None).ok()) {
                log.push((
                    Code::Readonly,
                    "phar error: Write operations disabled by the php.ini setting phar.readonly"
                        .to_string(),
                ));
                return false;
            }
            found.push((arch, entry[1..].to_vec()));
        }
        let (to_arch, to_file) = found.remove(1);
        let (arch, from_file) = found.remove(0);
        if arch != to_arch {
            return refuse(
                log,
                Code::RenameFailed,
                ", not within the same phar archive",
            );
        }
        let phar = match self.get_archive(&arch, None) {
            Ok(phar) => phar,
            Err(why) => return refuse(log, Code::RenameFailed, &format!(": {why}")),
        };
        let entry = phar.borrow().manifest.get(&from_file).cloned();
        let mut is_modified = false;
        let is_dir = match entry {
            Some(entry) => {
                if entry.borrow().is_deleted {
                    return refuse(
                        log,
                        Code::NotFound,
                        " from extracted phar archive, source has been deleted",
                    );
                }
                if from_file == to_file {
                    return true;
                }
                // transfer all data over to the new entry
                let mut new = entry.borrow().clone();
                new.filename.clone_from(&to_file);
                {
                    let mut e = entry.borrow_mut();
                    // (php reads the contents of what it was a link to from
                    // the archive's file, and those of one that was changed
                    // from nothing)
                    e.is_deleted = true;
                    e.metadata = Meta::default();
                    e.symlink = None;
                    e.tmp = None;
                    if e.fp_type != FpType::Mod {
                        e.fp = None;
                    }
                }
                if let Err(why) = self.copy_entry_fp(&phar, &entry, &mut new) {
                    phar.borrow_mut().manifest.remove(&to_file);
                    return refuse(log, Code::RenameFailed, &format!(": {why}"));
                }
                entry.borrow_mut().fp = None;
                is_modified = true;
                new.is_modified = true;
                let is_dir = new.is_dir;
                let new = Rc::new(RefCell::new(new));
                phar.borrow_mut().manifest.update(&to_file, new);
                is_dir
            }
            None if phar.borrow().virtual_dirs.contains(&from_file) => true,
            None => {
                return refuse(
                    log,
                    Code::NotFound,
                    " from extracted phar archive, source does not exist",
                )
            }
        };
        if is_dir {
            let mut p = phar.borrow_mut();
            let under = |name: &[u8]| {
                let rest = name.strip_prefix(&from_file[..])?;
                rest.starts_with(b"/")
                    .then(|| [&to_file[..], rest].concat())
            };
            is_modified |= rekey(&mut p.manifest, |name, e: &EntryRef| {
                let mut e = e.borrow_mut();
                let name = under(name).filter(|_| !e.is_deleted)?;
                e.is_modified = true;
                e.filename.clone_from(&name);
                Some(name)
            });
            let dir = |name: &[u8], _: &()| match name == from_file {
                true => Some(to_file.clone()),
                false => under(name),
            };
            rekey(&mut p.virtual_dirs, dir);
            rekey(&mut p.mounted_dirs, dir);
        }
        if is_modified {
            if let Err(why) = self.flush(&phar) {
                return refuse(log, Code::RenameFailed, &format!(": {why}"));
            }
        }
        true
    }

    /// The beginning of phar_wrapper_mkdir and _rmdir: the archive, its
    /// name in the URL and the directory's in it.
    fn dir_url(
        &self,
        url: &[u8],
        texts: [&str; 3],
        code: Code,
        log: &mut Log,
    ) -> Option<(ArchiveRef, Vec<u8>, Vec<u8>)> {
        let [no_archive, readonly, retrieving] = texts;
        self.sync();
        let Ok((arch, _)) = self.split_fname(url, 2, 2) else {
            log.push((Code::NotFound, no_archive.replace("%s", &s(url))));
            return None;
        };
        if self.is_readonly(self.get_archive(&arch, None).ok()) {
            log.push((Code::Readonly, readonly.replace("%s", &s(url))));
            return None;
        }
        let (arch, entry) = self.parse_url(url, b"w", log)?;
        let dir = entry[1..].to_vec();
        match self.get_archive(&arch, None) {
            Ok(phar) => Some((phar, arch, dir)),
            Err(why) => {
                log.push((
                    code,
                    format!(
                        "phar error: cannot {retrieving} directory \"{}\" in phar \"{}\", error retrieving phar information: {why}",
                        s(&dir),
                        s(&arch)
                    ),
                ));
                None
            }
        }
    }

    /// phar_wrapper_mkdir
    fn mkdir(&self, url: &[u8], log: &mut Log) -> bool {
        const TEXTS: [&str; 3] = [
            "phar error: cannot create directory \"%s\", no phar archive specified",
            "phar error: cannot create directory \"%s\", write operations disabled",
            "create",
        ];
        let Some((phar, arch, dir)) = self.dir_url(url, TEXTS, Code::MkdirFailed, log) else {
            return false;
        };
        let refuse = |log: &mut Log, code: Code, why: &str| {
            log.push((
                code,
                format!(
                    "phar error: cannot create directory \"{}\" in phar \"{}\", {why}",
                    s(&dir),
                    s(&arch)
                ),
            ));
            false
        };
        for (kind, what) in [(Dir::Only, "directory"), (Dir::No, "file")] {
            match self.entry_info(&phar, &dir, kind, true) {
                Ok(_) => {
                    return refuse(log, Code::AlreadyExists, &format!("{what} already exists"))
                }
                Err(why) if why.is_empty() => {}
                Err(why) => return refuse(log, Code::MkdirFailed, &why),
            }
        }
        let entry = {
            let p = phar.borrow();
            Entry {
                filename: dir.clone(),
                is_dir: true,
                is_modified: true,
                is_crc_checked: true,
                flags: 0o777,
                old_flags: 0o777,
                is_zip: p.is_zip,
                is_tar: p.is_tar,
                tar_type: if p.is_tar { b'5' } else { 0 },
                ..Entry::default()
            }
        };
        let added = phar
            .borrow_mut()
            .manifest
            .add(&dir, Rc::new(RefCell::new(entry)));
        if !added {
            return refuse(log, Code::MkdirFailed, "adding to manifest failed");
        }
        if let Err(why) = self.flush(&phar) {
            phar.borrow_mut().manifest.remove(&dir);
            return refuse(log, Code::MkdirFailed, &why);
        }
        phar.borrow_mut().add_virtual_dirs(&dir);
        true
    }

    /// phar_wrapper_rmdir
    fn rmdir(&self, url: &[u8], log: &mut Log) -> bool {
        const TEXTS: [&str; 3] = [
            "phar error: cannot remove directory \"%s\", no phar archive specified, or phar archive does not exist",
            "phar error: cannot rmdir directory \"%s\", write operations disabled",
            "remove",
        ];
        let Some((phar, arch, dir)) = self.dir_url(url, TEXTS, Code::RmdirFailed, log) else {
            return false;
        };
        let refuse = |log: &mut Log, code: Code, why: &str| {
            log.push((
                code,
                format!(
                    "phar error: cannot remove directory \"{}\" in phar \"{}\", {why}",
                    s(&dir),
                    s(&arch)
                ),
            ));
            false
        };
        let entry = match self.entry_info(&phar, &dir, Dir::Only, true) {
            Ok(entry) => entry,
            Err(why) if why.is_empty() => {
                return refuse(log, Code::NotFound, "directory does not exist")
            }
            Err(why) => return refuse(log, Code::RmdirFailed, &why),
        };
        {
            let p = phar.borrow();
            let inside = |name: &Rc<[u8]>| {
                name.strip_prefix(&dir[..])
                    .is_some_and(|rest| rest.starts_with(b"/"))
            };
            if p.manifest.iter().any(|(name, _)| inside(name))
                || p.virtual_dirs.iter().any(|(name, _)| inside(name))
            {
                log.push((
                    Code::RmdirFailed,
                    "phar error: Directory not empty".to_string(),
                ));
                return false;
            }
        }
        if entry.borrow().is_temp_dir {
            phar.borrow_mut().virtual_dirs.remove(&dir);
            return true;
        }
        {
            let mut e = entry.borrow_mut();
            e.is_deleted = true;
            e.is_modified = true;
        }
        if let Err(why) = self.flush(&phar) {
            return refuse(log, Code::RmdirFailed, &why);
        }
        true
    }

    /// What `op` does; false, with the warnings, where it fails.
    pub(super) fn change(&self, op: super::WriteOp, url: &[u8]) -> (bool, Log) {
        use super::WriteOp::*;
        let mut log = Log::new();
        let done = match op {
            Unlink => self.unlink(url, &mut log),
            Rename(to) => self.rename(url, to, &mut log),
            Mkdir => self.mkdir(url, &mut log),
            Rmdir => self.rmdir(url, &mut log),
        };
        (done, log)
    }

    /// phar_make_dirstream
    fn list(&self, phar: &Archive, dir: &[u8]) -> Vec<Vec<u8>> {
        if is_magic(dir) {
            return Vec::new();
        }
        let mut names: Vec<Vec<u8>> = Vec::new();
        for (key, _) in phar.manifest.iter() {
            let rest = if dir.is_empty() {
                if is_magic(key) {
                    continue;
                }
                &key[..]
            } else {
                match key.strip_prefix(dir).and_then(|r| r.strip_prefix(b"/")) {
                    Some(rest) => rest,
                    None => continue,
                }
            };
            let end = rest.iter().position(|&b| b == b'/').unwrap_or(rest.len());
            if end != 0 {
                names.push(rest[..end].to_vec());
            }
        }
        names.sort_unstable();
        names.dedup();
        // (reading ends at one that does not fit a php_stream_dirent)
        let fits = |name: &Vec<u8>| name.len() < libc::PATH_MAX as usize;
        let end = names.iter().position(|name| !fits(name));
        names.truncate(end.unwrap_or(names.len()));
        // (and is a C string)
        names.iter().map(|name| cstr(name).to_vec()).collect()
    }
}

/// Renames the keys of `table` in place, those that `name` gives another
/// for; whether there was one.
fn rekey<T: Clone>(
    table: &mut Table<T>,
    mut name: impl FnMut(&[u8], &T) -> Option<Vec<u8>>,
) -> bool {
    let mut any = false;
    let old: Vec<(Rc<[u8]>, T)> = table.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut new = Table::default();
    for (key, value) in old {
        match name(&key, &value) {
            Some(to) => {
                any = true;
                new.update(&to, value);
            }
            None => {
                new.add(&key, value);
            }
        }
    }
    if any {
        *table = new;
    }
    any
}

/// The `phar` options of the context a new entry is opened with.
fn context_options(host: &mut dyn Host, ctx: &Value, data: &EntryData) -> Result<(), Thrown> {
    let Value::Array(all) = host.stream_context_options(ctx) else {
        return Ok(());
    };
    let options = all.get(&ArrayKey::from_bytes(b"phar"));
    let Some(Value::Array(options)) = options.map(deref) else {
        return Ok(());
    };
    let get = |name: &[u8]| options.get(&ArrayKey::from_bytes(name)).map(deref);
    if let Some(Value::Int(comp)) = get(b"compress") {
        let mut e = data.entry.borrow_mut();
        if e.uncompressed_filesize == 0
            && e.compressed_filesize == 0
            && comp & !i64::from(COMPRESSED) == 0
        {
            e.flags = e.flags & !COMPRESSED | comp as u32;
        }
    }
    if let Some(value) = get(b"metadata") {
        let meta = super::metadata(host, value)?;
        data.entry.borrow_mut().metadata = meta;
        data.phar.borrow_mut().is_modified = true;
    }
    Ok(())
}

/// The stat data that opened files and url_stat have of an entry, or of a
/// directory that is none (phar_dostat).
pub(super) fn stat(phar: &Archive, entry: Option<&Entry>) -> StatInfo {
    let (is_dir, size, perms, time, ino) = match entry {
        Some(e) if !e.is_temp_dir => {
            let size = if e.is_dir { 0 } else { e.uncompressed_filesize };
            (e.is_dir, size, e.flags & 0o777, e.timestamp, e.inode)
        }
        _ => (true, 0, 0o777, phar.max_timestamp, 0),
    };
    let perms = if phar.is_writeable {
        perms
    } else {
        perms & 0o555
    };
    let time = i64::from(time);
    StatInfo {
        is_dir,
        is_regular: !is_dir,
        size: u64::from(size),
        mtime: time,
        atime: time,
        ctime: time,
        dev: 0xc,
        ino: i64::from(ino),
        mode: perms | if is_dir { 0o040_000 } else { 0o100_000 },
        nlink: 1,
        uid: 0,
        gid: 0,
        rdev: -1,
        blksize: -1,
        blocks: -1,
    }
}

/// What the entry holds.
fn whole(data: &EntryData) -> Vec<u8> {
    let size = data.entry.borrow().uncompressed_filesize as usize;
    let fp = data.fp.as_ref();
    fp.map_or_else(Vec::new, |fp| fp.read_some(data.zero, size))
}

/// phar_ops
struct EntryStream {
    phar: Weak<Phar>,
    /// None when it is closed.
    data: Option<EntryData>,
}

impl EntryStream {
    /// The entry that is read, and its size; none to read for one that is
    /// gone (`seek`: that can still be sought in).
    fn source(&self, seek: bool) -> Option<(&EntryData, usize)> {
        let data = self.data.as_ref()?;
        let is_link = data.entry.borrow().symlink.is_some();
        let link = match is_link {
            true => self.phar.upgrade()?.link_source(&data.phar, &data.entry),
            false => None,
        };
        let e = link.as_ref().unwrap_or(&data.entry).borrow();
        (seek || !e.is_deleted).then_some((data, e.uncompressed_filesize as usize))
    }
}

impl StreamOps for EntryStream {
    fn label(&self) -> &'static str {
        "phar stream"
    }

    /// phar_stream_read
    fn read(&mut self, buf: &mut [u8], eof: &mut bool, _: &mut Vec<(i64, String)>) -> isize {
        let Some((data, size)) = self.source(false) else {
            *eof = true;
            return -1;
        };
        let (at, len) = (data.position, size.saturating_sub(data.position));
        let len = len.min(buf.len());
        let got = match &data.fp {
            Some(fp) => fp.read_at(data.zero + at, &mut buf[..len]),
            None => 0,
        };
        *eof = at + got == size;
        if let Some(data) = &mut self.data {
            data.position = at + got;
        }
        got as isize
    }

    /// phar_stream_write
    fn write(&mut self, buf: &[u8]) -> isize {
        let Some(data) = &mut self.data else {
            return -1;
        };
        let at = data.zero + data.position;
        let done = match &data.fp {
            Some(fp) => fp.write_noting(at, buf).is_ok(),
            None => {
                plain_wrapper::write_refused(buf.len());
                false
            }
        };
        if !done {
            let msg = format!(
                "phar error: Could not write {} characters to \"{}\" in phar \"{}\"",
                buf.len(),
                super::source::shown(&data.entry.borrow().filename),
                super::source::shown(&data.phar.borrow().fname),
            );
            stream_errors::push(StreamError::warning(
                Code::WriteFailed,
                OF_STREAM,
                raw(&msg),
            ));
            return -1;
        }
        data.position += buf.len();
        let mut e = data.entry.borrow_mut();
        e.uncompressed_filesize = e.uncompressed_filesize.max(data.position as u32);
        e.compressed_filesize = e.uncompressed_filesize;
        e.old_flags = e.flags;
        e.is_modified = true;
        buf.len() as isize
    }

    /// phar_stream_flush
    fn flush(&mut self) -> i32 {
        let (Some(data), Some(phar)) = (&self.data, self.phar.upgrade()) else {
            return 0;
        };
        if !data.entry.borrow().is_modified {
            return 0;
        }
        data.entry.borrow_mut().timestamp = now();
        match phar.flush(&data.phar) {
            Ok(true) => 0,
            Ok(false) => -1,
            Err(why) if why.is_empty() => -1,
            Err(why) => {
                stream_errors::push(StreamError::warning(
                    Code::FlushFailed,
                    OF_STREAM,
                    raw(&why),
                ));
                -1
            }
        }
    }

    fn can_seek(&self) -> bool {
        true
    }

    /// phar_stream_seek
    fn seek(&mut self, offset: i64, whence: i32, newoffs: &mut i64) -> i32 {
        let Some((data, size)) = self.source(true) else {
            return -1;
        };
        let from = match whence {
            libc::SEEK_END => size,
            libc::SEEK_CUR => data.position,
            _ => 0,
        };
        match usize::try_from((from as i64).wrapping_add(offset)) {
            Ok(to) if to <= size => {
                if let Some(data) = &mut self.data {
                    data.position = to;
                }
                *newoffs = to as i64;
                0
            }
            _ => -1,
        }
    }

    fn stat(&mut self) -> Option<StatInfo> {
        let data = self.data.as_ref()?;
        let info = stat(&data.phar.borrow(), Some(&data.entry.borrow()));
        Some(info)
    }

    /// phar_stream_close: an archive that nothing was written to is flushed
    /// too.
    fn close(&mut self, _: &mut dyn Host) -> Result<bool, Thrown> {
        let done = self.flush();
        if let (Some(data), Some(phar)) = (self.data.take(), self.phar.upgrade()) {
            phar.entry_delref(data);
        }
        Ok(done == 0)
    }
}

/// `PHAR_G()`, which is the wrapper too.
#[derive(Default)]
pub(super) struct Wrapper {
    pub phar: Rc<Phar>,
    /// Why an include just now got no stub from an archive.
    stubless: RefCell<Option<Log>>,
    /// The URL that an include just now looks for: what is wrong with it is
    /// said once, by the open that follows.
    including: RefCell<Vec<u8>>,
}

impl StreamWrapper for Wrapper {
    fn exists(&self, url: &[u8]) -> bool {
        self.phar.url_stat(url).is_some()
    }

    fn get_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        let mut log = Log::new();
        let opened = self
            .phar
            .open_url(None, url, b"rb", &Value::Null, &mut log)
            .ok()?;
        let including = self.including.take() == url;
        let Some(opened) = opened else {
            if including {
                *self.stubless.borrow_mut() = Some(log.clone());
            }
            note(log);
            return None;
        };
        let contents = whole(&opened);
        self.phar.entry_delref(opened);
        Some(contents)
    }

    fn include_contents(&self, url: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        let mut log = Log::new();
        let (arch, entry) = self.phar.parse_url(url, b"rb", &mut log)?;
        if entry != b"/" {
            *self.including.borrow_mut() = url.to_vec();
            return None;
        }
        // retrieve the stub
        let phar = self.phar.get_archive(&arch, None).ok()?;
        let fname = phar.borrow().fname.clone();
        if !(phar.borrow().is_tar || phar.borrow().is_zip) {
            let Some(fp) = self.phar.archive_fp(&phar) else {
                // (what the include says comes from opening the URL)
                let why = format!("phar error: could not reopen phar \"{}\"", shown(&fname));
                *self.stubless.borrow_mut() = Some(vec![(Code::OpenFailed, why)]);
                return None;
            };
            phar.borrow_mut().refcount += 1;
            let stub = fp.read_some(0, phar.borrow().halt_offset);
            self.phar.archive_delref(&phar);
            return Some((fname, stub));
        }
        let url = [b"phar://", &fname[..], b"/", STUB].concat();
        let stub = self.get_contents(&url);
        if stub.is_none() {
            let why = format!("phar error: \"\" is not a file in phar \"{}\"", s(&arch));
            *self.stubless.borrow_mut() = Some(vec![(Code::NotFound, why)]);
        }
        Some((fname, stub?))
    }

    fn has_stream_opener(&self) -> bool {
        true
    }

    fn open_stream(
        &self,
        host: &mut dyn Host,
        url: &[u8],
        mode: &[u8],
        ctx: &Value,
        _diags: &mut Vec<(i64, String)>,
    ) -> Result<Option<Option<OpsStream>>, Thrown> {
        let mut log = Log::new();
        self.including.take();
        if let Some(why) = self.stubless.take() {
            note(why);
            return Ok(Some(None));
        }
        let opened = self.phar.open_url(Some(host), url, mode, ctx, &mut log)?;
        note(log);
        Ok(Some(opened.map(|data| {
            let ops = EntryStream {
                phar: Rc::downgrade(&self.phar),
                data: Some(data),
            };
            let mut stream = OpsStream::new(Box::new(ops), mode, url.to_vec());
            stream.wrapper_label = Some("phar");
            stream
        })))
    }

    fn stat(&self, url: &[u8]) -> Option<StatInfo> {
        self.phar.url_stat(url)
    }

    /// phar_wrapper_open_dir
    fn opendir(&self, url: &[u8]) -> Option<Vec<Vec<u8>>> {
        let mut log = Log::new();
        let Some((arch, entry)) = self.phar.parse_url(url, b"r", &mut log) else {
            log.push((
                Code::InvalidUrl,
                format!("phar url \"{}\" is unknown", s(url)),
            ));
            note(log);
            return None;
        };
        let phar = match self.phar.get_archive(&arch, None) {
            Ok(phar) => phar,
            Err(why) => {
                let why = match why.is_empty() {
                    true => format!("phar file \"{}\" is unknown", s(&arch)),
                    false => why,
                };
                note(vec![(Code::NotFound, why)]);
                return None;
            }
        };
        let dir = &entry[1..];
        let p = phar.borrow();
        if dir.is_empty() {
            return Some(self.phar.list(&p, dir));
        }
        if let Some(e) = p.manifest.get(dir) {
            let e = e.borrow();
            if !e.is_dir {
                return None;
            }
            if let Some(tmp) = e.tmp.clone().filter(|_| e.is_mounted) {
                drop(e);
                drop(p);
                return self.mounted_dir(&tmp);
            }
            return Some(self.phar.list(&p, dir));
        }
        let known = p.manifest.iter().any(|(name, _)| name.starts_with(dir));
        known.then(|| self.phar.list(&p, dir))
    }

    fn canonical(&self, url: &[u8]) -> Option<Vec<u8>> {
        let (phar, name) = self.phar.resolved(url)?;
        let p = phar.borrow();
        let name = match p.manifest.get(&name) {
            Some(e) => e.borrow().filename.clone(),
            None => name,
        };
        Some([b"phar://", &p.fname[..], b"/", &name].concat())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl Wrapper {
    /// php_stream_opendir of a directory outside of the archive.
    fn mounted_dir(&self, dir: &[u8]) -> Option<Vec<Vec<u8>>> {
        use std::os::unix::ffi::OsStringExt;
        if dir.starts_with(b"phar://") {
            return self.opendir(dir);
        }
        if !crate::main::fopen_wrappers::check_queued(dir, true) {
            return None;
        }
        let found = std::fs::read_dir(crate::zend::virtual_cwd::os_path(dir)).ok()?;
        let names = found.flatten().map(|e| e.file_name().into_vec());
        Some(
            [b".".to_vec(), b"..".to_vec()]
                .into_iter()
                .chain(names)
                .collect(),
        )
    }
}
