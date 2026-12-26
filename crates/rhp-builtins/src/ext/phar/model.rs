//! phar_internal.h's structures and what phar.c does with their reference
//! counts: an [`Archive`] with its manifest of [`Entry`]s, which the Phar,
//! PharData and PharFileInfo objects and the `phar://` streams share, and
//! [`Phar`], the module's globals.
//!
//! The reference counts are php's own numbers, because it tells by them
//! which archive may be forgotten, renamed or deleted; memory is Rust's.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use rhp_values::Value;

use super::source::{shown, Fp, Stream};

/// The text of an error (names in it as [`shown`] gives them); empty where
/// php fails and has none.
pub(super) type Why = String;

/// `%s` of a name in a message: it ends at a NUL.
pub(super) fn s(name: &[u8]) -> String {
    shown(cstr(name))
}

/// `spprintf(error, 4096, ...)`
pub(super) fn limited(why: String) -> Why {
    match why.len() {
        0..4096 => why,
        _ => {
            let end = (0..=4095).rev().find(|&i| why.is_char_boundary(i));
            why[..end.unwrap_or(0)].to_string()
        }
    }
}

pub(super) fn cstr(field: &[u8]) -> &[u8] {
    let end = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    &field[..end]
}

/// A HashTable with string keys: an insertion order that updates keep.
pub(super) struct Table<T> {
    index: HashMap<Rc<[u8]>, usize>,
    slots: Vec<Option<(Rc<[u8]>, T)>>,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Table {
            index: HashMap::new(),
            slots: Vec::new(),
        }
    }
}

impl<T> Table<T> {
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn contains(&self, key: &[u8]) -> bool {
        self.index.contains_key(key)
    }

    pub fn get(&self, key: &[u8]) -> Option<&T> {
        let slot = self.slots[*self.index.get(key)?].as_ref();
        slot.map(|(_, v)| v)
    }

    /// zend_hash_add: false if the key is there.
    pub fn add(&mut self, key: &[u8], value: T) -> bool {
        if self.contains(key) {
            return false;
        }
        let key: Rc<[u8]> = key.into();
        self.index.insert(key.clone(), self.slots.len());
        self.slots.push(Some((key, value)));
        true
    }

    /// zend_hash_update
    pub fn update(&mut self, key: &[u8], value: T) {
        match self.index.get(key) {
            Some(&i) => {
                if let Some((_, v)) = &mut self.slots[i] {
                    *v = value;
                }
            }
            None => {
                self.add(key, value);
            }
        }
    }

    pub fn remove(&mut self, key: &[u8]) -> Option<T> {
        let at = self.index.remove(key)?;
        let (_, value) = self.slots[at].take()?;
        if self.slots.len() > 32 && self.index.len() * 2 < self.slots.len() {
            self.slots.retain(Option::is_some);
            for (i, slot) in self.slots.iter().enumerate() {
                if let Some(at) = slot.as_ref().and_then(|(k, _)| self.index.get_mut(k)) {
                    *at = i;
                }
            }
        }
        Some(value)
    }

    pub fn clear(&mut self) {
        self.index.clear();
        self.slots.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Rc<[u8]>, &T)> {
        self.slots.iter().flatten().map(|(k, v)| (k, v))
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.iter().map(|(_, v)| v)
    }
}

/// phar_metadata_tracker
#[derive(Clone, Default)]
pub(super) struct Meta {
    /// The value that was set, if it was.
    pub val: Option<Value>,
    /// It serialized.
    pub str: Option<Rc<[u8]>>,
}

impl Meta {
    /// phar_parse_metadata_lazy
    pub fn parsed(data: &[u8]) -> Meta {
        Meta {
            val: None,
            str: (!data.is_empty()).then(|| data.into()),
        }
    }

    /// phar_metadata_tracker_has_data
    pub fn has_data(&self) -> bool {
        self.val.is_some() || self.str.is_some()
    }

    pub fn bytes(&self) -> &[u8] {
        self.str.as_deref().unwrap_or_default()
    }
}

/// enum phar_fp_type
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum FpType {
    /// in `phar->fp`
    #[default]
    Fp,
    /// uncompressed, in `phar->ufp`
    Ufp,
    /// modified, in `entry->fp`
    Mod,
    /// mounted: the file `entry->tmp`
    Tmp,
}

/// phar_entry_info
#[derive(Clone, Default)]
pub(super) struct Entry {
    pub uncompressed_filesize: u32,
    pub timestamp: u32,
    pub compressed_filesize: u32,
    pub crc32: u32,
    pub flags: u32,
    pub old_flags: u32,
    pub metadata: Meta,
    pub filename: Vec<u8>,
    pub offset_abs: usize,
    pub offset: usize,
    pub header_offset: usize,
    pub fp: Option<Fp>,
    pub fp_type: FpType,
    pub fp_refcount: i32,
    pub fileinfo_lock_count: u32,
    /// The file behind a mounted entry.
    pub tmp: Option<Vec<u8>>,
    pub symlink: Option<Vec<u8>>,
    pub tar_type: u8,
    pub inode: u16,
    pub is_crc_checked: bool,
    pub is_modified: bool,
    pub is_deleted: bool,
    pub is_dir: bool,
    pub is_mounted: bool,
    pub is_temp_dir: bool,
    pub is_tar: bool,
    pub is_zip: bool,
}

pub(super) type EntryRef = Rc<RefCell<Entry>>;

impl Entry {
    /// phar_entry_can_remove
    pub fn can_remove(&self) -> bool {
        self.fp_refcount == 0 && self.fileinfo_lock_count == 0
    }

    /// phar_set_inode: the low 16 bits of zend's hash of the archive's name
    /// and the entry's, at most MAXPATHLEN bytes.
    pub fn set_inode(&mut self, fname: &[u8]) {
        let name = fname.iter().chain(&self.filename).take(1024);
        let hash = name.fold(5381u64, |h, &b| {
            // (`char` is signed on x86-64 and unsigned on arm64)
            let b = match cfg!(target_arch = "x86_64") {
                true => b as i8 as u64,
                false => u64::from(b),
            };
            h.wrapping_mul(33).wrapping_add(b)
        });
        self.inode = hash as u16;
    }

    /// The end of a symlink when its entry is written.
    pub fn unlink(&mut self) {
        if self.symlink.take().is_some() {
            self.tar_type = if self.is_tar { b'0' } else { 0 };
        }
    }
}

/// phar_archive_data
#[derive(Default)]
pub(super) struct Archive {
    pub fname: Vec<u8>,
    /// Where in `fname` its extension begins.
    pub ext: Option<usize>,
    pub alias: Option<Vec<u8>>,
    pub version: String,
    pub halt_offset: usize,
    pub manifest: Table<EntryRef>,
    pub virtual_dirs: Table<()>,
    pub mounted_dirs: Table<()>,
    pub flags: u32,
    pub max_timestamp: u32,
    pub refcount: i32,
    pub fp: Option<Fp>,
    pub ufp: Option<Fp>,
    pub sig_flags: u32,
    /// In hexadecimal digits.
    pub signature: Option<String>,
    pub metadata: Meta,
    pub is_temporary_alias: bool,
    pub is_modified: bool,
    pub is_writeable: bool,
    pub is_brandnew: bool,
    /// Its file did not take what was written last (php has no such flag),
    /// so the archive is read again when nothing uses it any more.
    pub is_unwritten: bool,
    pub donotflush: bool,
    pub is_zip: bool,
    pub is_tar: bool,
    pub is_data: bool,
}

pub(super) type ArchiveRef = Rc<RefCell<Archive>>;

impl Archive {
    /// `phar->ext`
    pub fn set_ext(&mut self) {
        let base = self.fname.iter().rposition(|&b| b == b'/');
        self.ext = base.and_then(|base| {
            let dot = self.fname[base..].iter().position(|&b| b == b'.');
            dot.map(|i| base + i)
        });
    }

    pub fn ext(&self) -> &[u8] {
        self.ext.map_or(b"", |at| &self.fname[at..])
    }

    /// phar_add_virtual_dirs
    pub fn add_virtual_dirs(&mut self, name: &[u8]) {
        let mut name = name;
        while let Some(at) = name.iter().rposition(|&b| b == b'/').filter(|&at| at != 0) {
            name = &name[..at];
            if !self.virtual_dirs.add(name, ()) {
                break;
            }
        }
    }

    /// The entries as they are now, for a loop that changes them.
    pub fn entries(&self) -> Vec<EntryRef> {
        self.manifest.values().cloned().collect()
    }

    /// An alias the archive was given, not its own name.
    pub fn own_alias(&self) -> &[u8] {
        self.alias.as_deref().unwrap_or_default()
    }
}

/// phar_entry_data: an entry in use.
pub(super) struct EntryData {
    pub phar: ArchiveRef,
    pub fp: Option<Fp>,
    pub position: usize,
    pub zero: usize,
    pub entry: EntryRef,
}

/// The last archive phar_get_archive found.
struct Last {
    phar: ArchiveRef,
    alias: Vec<u8>,
}

/// PHAR_G()
#[derive(Default)]
pub struct Phar {
    pub(super) fname_map: RefCell<Table<ArchiveRef>>,
    pub(super) alias_map: RefCell<HashMap<Vec<u8>, ArchiveRef>>,
    last: RefCell<Option<Last>>,
    /// `phar.readonly` as it was when the archives were told of it.
    told: Cell<Option<bool>>,
    /// The directory in its archive of the first file that ran from one, if
    /// it is in one.
    pub(super) cwd: RefCell<Option<Option<Vec<u8>>>>,
    pub(super) openssl_privatekey: RefCell<Option<Vec<u8>>>,
    /// The stub that runs as the main script: php has its file open until
    /// the request ends, and with it the archive.
    pub(super) main_stub: RefCell<Option<EntryData>>,
}

impl Phar {
    /// `PHAR_G(readonly)`
    pub(super) fn readonly(&self) -> bool {
        super::ini_flag(b"phar.readonly")
    }

    /// phar_ini_modify_handler: changing `phar.readonly` changes
    /// `is_writeable` of the open archives. That is made up for before
    /// anything is done with one.
    pub(super) fn sync(&self) {
        let now = self.readonly();
        if self.told.replace(Some(now)).is_none_or(|was| was == now) {
            return;
        }
        for phar in self.fname_map.borrow().values() {
            let mut phar = phar.borrow_mut();
            if !phar.is_data {
                phar.is_writeable = !now;
            }
        }
    }

    /// Invalidates the cache of phar_get_archive.
    pub(super) fn forget_last(&self) {
        self.last.take();
    }

    /// Takes `phar` out of phar_fname_map, with what destroy_phar_data does
    /// to it; whether it was there.
    pub(super) fn close(&self, fname: &[u8]) -> bool {
        let Some(phar) = self.fname_map.borrow_mut().remove(fname) else {
            return false;
        };
        self.alias_map
            .borrow_mut()
            .retain(|_, a| !Rc::ptr_eq(a, &phar));
        phar.borrow_mut().refcount -= 1;
        true
    }

    /// phar_archive_delref: whether the archive is gone.
    pub(super) fn archive_delref(&self, phar: &ArchiveRef) -> bool {
        let (gone, fname) = {
            let mut p = phar.borrow_mut();
            p.refcount -= 1;
            if p.refcount > 0 {
                return false;
            }
            if p.refcount < 0 {
                (true, p.fname.clone())
            } else {
                self.forget_last();
                // a new archive that was never flushed
                let mut gone = p.manifest.is_empty() || p.is_unwritten;
                if p.fp.is_some() && (p.flags & super::WHOLE == 0 || p.alias.is_none()) {
                    p.fp = None;
                    gone |= p.flags & super::WHOLE != 0;
                }
                (gone, p.fname.clone())
            }
        };
        if gone {
            self.close(&fname);
        }
        gone
    }

    /// phar_entry_delref
    pub(super) fn entry_delref(&self, data: EntryData) {
        {
            let mut e = data.entry.borrow_mut();
            e.fp_refcount = (e.fp_refcount - 1).max(0);
        }
        self.archive_delref(&data.phar);
    }

    /// phar_free_alias: closes an archive that nothing uses.
    pub(super) fn free_alias(&self, phar: &ArchiveRef) -> bool {
        let fname = {
            let p = phar.borrow();
            if p.refcount != 0 {
                return false;
            }
            p.fname.clone()
        };
        if !self.close(&fname) {
            return false;
        }
        self.forget_last();
        true
    }

    fn note_last(&self, phar: &ArchiveRef, alias: &[u8]) {
        *self.last.borrow_mut() = Some(Last {
            phar: phar.clone(),
            alias: alias.to_vec(),
        });
    }

    /// Whether `alias` may be the alias of `phar`, which has one.
    fn alias_differs(phar: &Archive, alias: &[u8]) -> bool {
        !phar.is_temporary_alias && phar.own_alias() != alias
    }

    /// `phar` gets the alias `alias`.
    fn realias(&self, phar: &ArchiveRef, alias: &[u8]) {
        let mut map = self.alias_map.borrow_mut();
        map.remove(phar.borrow().own_alias());
        map.entry(alias.to_vec()).or_insert_with(|| phar.clone());
    }

    /// phar_get_archive: the open archive `fname` (its file or an alias),
    /// connected to `alias` if there is one. `Err` is empty when it is not
    /// open.
    pub(super) fn get_archive(
        &self,
        fname: &[u8],
        alias: Option<&[u8]>,
    ) -> Result<ArchiveRef, Why> {
        let alias = alias.filter(|a| !a.is_empty());
        let overloaded = |alias: &[u8], phar: &Archive| {
            Err(format!(
                "alias \"{}\" is already used for archive \"{}\" cannot be overloaded with \"{}\"",
                s(alias),
                s(&phar.fname),
                s(fname)
            ))
        };
        let last = self.last.borrow().as_ref().map(|l| l.phar.clone());
        if let Some(phar) = last.clone().filter(|p| p.borrow().fname == fname) {
            if let Some(alias) = alias {
                if Self::alias_differs(&phar.borrow(), alias) {
                    return overloaded(alias, &phar.borrow());
                }
                self.realias(&phar, alias);
                self.note_last(&phar, alias);
            }
            return Ok(phar);
        }
        if let Some(alias) = alias {
            let cached = self
                .last
                .borrow()
                .as_ref()
                .is_some_and(|l| l.alias == alias);
            let phar = match last.filter(|_| cached) {
                Some(phar) => Some(phar),
                None => self.alias_map.borrow().get(alias).cloned(),
            };
            if let Some(phar) = phar {
                if phar.borrow().fname != fname {
                    let why = overloaded(alias, &phar.borrow());
                    // (php drops the message as it closes the other one)
                    return match self.free_alias(&phar) {
                        true => Err(Why::new()),
                        false => why,
                    };
                }
                self.note_last(&phar, alias);
                return Ok(phar);
            }
        }
        if fname.is_empty() {
            return Err(Why::new());
        }
        let known = self.fname_map.borrow().get(fname).cloned();
        if let Some(phar) = known {
            if let Some(alias) = alias {
                if Self::alias_differs(&phar.borrow(), alias) {
                    return overloaded(alias, &phar.borrow());
                }
                self.realias(&phar, alias);
            }
            self.note_last(&phar, phar.borrow().own_alias());
            return Ok(phar);
        }
        let known = self.alias_map.borrow().get(fname).cloned();
        if let Some(phar) = known {
            self.note_last(&phar, phar.borrow().own_alias());
            return Ok(phar);
        }
        let real = crate::zend::virtual_cwd::expand_filepath(fname);
        let known = self.fname_map.borrow().get(&real).cloned();
        let phar = known.ok_or_else(Why::new)?;
        if let Some(alias) = alias {
            let mut map = self.alias_map.borrow_mut();
            map.entry(alias.to_vec()).or_insert_with(|| phar.clone());
        }
        self.note_last(&phar, phar.borrow().own_alias());
        Ok(phar)
    }
}

/// php_stream_fopen_tmpfile() with this in it.
pub(super) fn tmpfile_with(data: &[u8]) -> Fp {
    Stream::of(data.to_vec())
}
