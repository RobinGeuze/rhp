//! Names of archives and of the entries in them (phar.c and
//! phar_path_check.re).

use super::model::Phar;
use crate::main::streams::StatInfo;

/// phar_path_check: the entry `path` names (without a leading slash, cut
/// at `?`), or what is wrong with it.
pub(super) fn path_check(path: &[u8]) -> Result<&[u8], &'static str> {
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
pub(super) fn is_magic(path: &[u8]) -> bool {
    let path = path.strip_prefix(b"/").unwrap_or(path);
    path.strip_prefix(b".phar")
        .is_some_and(|rest| matches!(rest.first(), None | Some(b'/' | b'\\')))
}

/// phar_fix_filepath: what follows an archive's name, `/` and the entry in
/// it, without empty, `.` and `..` segments. A path that is a single
/// segment stays as it is, however many slashes begin it.
pub(super) fn fix_filepath(path: &[u8]) -> Vec<u8> {
    let after = path.strip_prefix(b"/").unwrap_or(path);
    let slashes = after.iter().take_while(|&&b| b == b'/').count();
    let first = &after[slashes..];
    if !first.contains(&b'/') && !first.is_empty() {
        return match first {
            b"." | b".." => b"/".to_vec(),
            _ => path.to_vec(),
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
pub(super) fn fix_filepath_in(path: &[u8], cwd: &[u8]) -> Vec<u8> {
    if !path.starts_with(b"./") || path.len() == 2 || cwd.is_empty() {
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

/// What phar_detect_phar_fname_ext leaves of a name.
pub(super) enum Ext {
    /// The extension is these bytes of it; the archive's name ends there.
    Found(usize, usize),
    /// `ext_len` -1: the first segment, this long, is an alias.
    Alias(usize),
    /// `ext_len` -2: a URL.
    Url,
    /// There is none; whether `ext_str` was set.
    None(bool),
}

/// The archive in a name and the entry (phar_split_fname_ex), or whether
/// the name had an extension at all.
pub(super) type Split = Result<(Vec<u8>, Vec<u8>), bool>;

impl Phar {
    /// php_stream_stat_path, which open_basedir governs; `phar://` too.
    pub(super) fn stat_path(&self, path: &[u8]) -> Option<StatInfo> {
        if path.starts_with(b"phar://") {
            return self.url_stat(path);
        }
        crate::main::fopen_wrappers::check_queued(path, true)
            .then(|| crate::main::streams::sys_stat(path, false))?
    }

    /// phar_analyze_path: whether the file `file` exists (`for_create` 0),
    /// or could be made (1: and does not exist, 2: either).
    fn analyze_path(&self, file: &[u8], for_create: u8) -> bool {
        let real = crate::zend::virtual_cwd::expand_filepath(file);
        // (an archive that is open may have no file yet)
        if self.fname_map.borrow().contains(&real) {
            return true;
        }
        if let Some(st) = self.stat_path(file) {
            return !st.is_dir && for_create != 1;
        }
        if for_create == 0 {
            return false;
        }
        let dir = match file.iter().rposition(|&b| b == b'/') {
            Some(slash) => &file[..slash],
            None => match real.iter().rposition(|&b| b == b'/') {
                Some(slash) => &real[..slash],
                None => return false,
            },
        };
        !dir.is_empty() && self.stat_path(dir).is_some_and(|st| st.is_dir)
    }

    /// phar_check_str: whether the extension `ext..end` of `fname` is one an
    /// archive may have.
    fn check_str(
        &self,
        fname: &[u8],
        (ext, end): (usize, usize),
        executable: u8,
        for_create: u8,
    ) -> bool {
        let len = end - ext;
        if len >= 50 {
            return false;
        }
        let tail = &fname[ext..];
        let at = |i: usize| tail.get(i).copied();
        let phar = tail.windows(5).position(|w| w == b".phar");
        let ends = |p: usize| matches!(at(p + 5), None | Some(b'/' | b'.'));
        let slash_before = |p: usize| ext + p > 0 && fname[ext + p - 1] == b'/';
        let ok = if executable == 1 {
            // (php's length is unsigned: one that begins behind the
            // extension passes)
            phar.is_some_and(|p| {
                !(p != 0 && slash_before(p)) && len.wrapping_sub(p) >= 5 && ends(p)
            })
        } else {
            let is_phar = phar.is_some_and(|p| !slash_before(p) && ends(p));
            !(executable == 0 && is_phar) && !matches!(at(1), None | Some(b'.' | b'/'))
        };
        ok && self.analyze_path(&fname[..end], for_create)
    }

    /// phar_detect_phar_fname_ext. `executable`: 0 for data archives, 1 for
    /// phars, 2 for either. With `complete`, `fname` is an archive's name
    /// and has no entry.
    pub(super) fn detect_ext(
        &self,
        fname: &[u8],
        executable: u8,
        for_create: u8,
        complete: bool,
    ) -> Ext {
        if fname.len() <= 1 {
            return Ext::None(false);
        }
        if let Some(p) = fname.iter().position(|&b| b == b'/').filter(|&p| p > 0) {
            if fname[p - 1] == b':' && fname.get(p + 1) == Some(&b'/') {
                return Ext::Url;
            }
            if self.alias_map.borrow().contains_key(&fname[..p]) {
                return Ext::Alias(p);
            }
        }
        let open = {
            let map = self.fname_map.borrow();
            let found = |(key, phar): (&[u8], &super::model::ArchiveRef)| {
                let phar = phar.borrow();
                (key.len(), phar.ext().len(), phar.is_data)
            };
            match complete {
                true => map.get(fname).map(|p| found((fname, p))),
                false => map
                    .iter()
                    .find(|(k, _)| {
                        fname.starts_with(k) && matches!(fname.get(k.len()), None | Some(b'/' | 0))
                    })
                    .map(|(k, p)| found((k, p))),
            }
        };
        if let Some((len, ext, is_data)) = open {
            return match executable == 2 || is_data == (executable == 0) {
                true => Ext::Found(len - ext, len),
                false => Ext::None(true),
            };
        }
        let mut from = 1;
        let mut seen = false;
        while let Some(p) = fname[from..].iter().position(|&b| b == b'.') {
            let dot = from + p;
            from = dot + 1;
            // a dot file is no extension
            if matches!(fname[dot - 1], b'/' | 0) {
                seen = false;
                continue;
            }
            let slash = fname[dot..].iter().position(|&b| b == b'/');
            let end = slash.map_or(fname.len(), |i| dot + i);
            if self.check_str(fname, (dot, end), executable, for_create) {
                return Ext::Found(dot, end);
            }
            if slash.is_none() {
                return Ext::None(true);
            }
            seen = true;
        }
        Ext::None(seen)
    }

    /// phar_split_fname_ex: a name (with or without `phar://`) as its
    /// archive and the entry in it, `/` when it has none.
    pub(super) fn split_fname(&self, fname: &[u8], executable: u8, for_create: u8) -> Split {
        if fname.contains(&0) {
            return Err(true);
        }
        let name = match fname.get(..7) {
            Some(p) if p.eq_ignore_ascii_case(b"phar://") => &fname[7..],
            _ => fname,
        };
        let end = match self.detect_ext(name, executable, for_create, false) {
            Ext::Found(_, end) | Ext::Alias(end) => end,
            Ext::Url => return Err(false),
            Ext::None(ext) => return Err(ext),
        };
        let entry = match &name[end..] {
            b"" => b"/".to_vec(),
            entry => fix_filepath(entry),
        };
        Ok((name[..end].to_vec(), entry))
    }
}
