//! phar_object.c: what the methods of Phar, PharData and PharFileInfo do.
//! The classes are prelude classes (`prelude.php`), whose methods call
//! [`fn_archive`] and [`fn_entry`] with their name; which archive or entry
//! an object is of is its payload.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, ObjectHandle, PhpArray, Value};

use super::model::{limited, s, Archive, ArchiveRef, Entry, EntryRef, FpType, Meta, Phar, Why};
use super::native::{alias_ok, now};
use super::path::{is_magic, path_check, Ext};
use super::source::{self, raw, shown, Fp, Stream};
use super::tar::{named, ALIAS, STUB};
use super::util::{Dir, Open};
use super::{COMPRESSED, COMPRESSED_BZ2, COMPRESSED_GZ, WHOLE, WHOLE_BZ2, WHOLE_GZ};
use crate::main::streams::stream_errors::{self, Kind};
use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers};
use crate::zend::virtual_cwd;
use crate::{Host, Thrown};

const PHAR: i64 = 1;
const TAR: i64 = 2;
const ZIP: i64 = 3;
/// PHAR_FORMAT_SAME's and PHAR_FILE_COMPRESSED_NONE's old values, which the
/// methods still take.
const SAME: i64 = 9_021_976;

const READONLY: &str = "Write operations disabled by the php.ini setting phar.readonly";
const NOT_WRITTEN: &str = "Cannot write out phar archive, phar is read-only";

type Done = Result<Value, Thrown>;

fn bad_call(why: impl Into<String>) -> Thrown {
    Thrown::error("BadMethodCallException", why.into())
}

fn unexpected(why: impl Into<String>) -> Thrown {
    Thrown::error("UnexpectedValueException", why.into())
}

fn runtime(why: impl Into<String>) -> Thrown {
    Thrown::error("RuntimeException", why.into())
}

fn exception(why: impl Into<String>) -> Thrown {
    Thrown::error("PharException", why.into())
}

/// phar_archive_object
struct ArchiveObject {
    phar: Rc<Phar>,
    archive: ArchiveRef,
    /// phar_build's `fp`, that what an iterator gives is put into.
    build: RefCell<Option<Fp>>,
}

impl Drop for ArchiveObject {
    /// phar_spl_foreign_dtor
    fn drop(&mut self) {
        self.phar.archive_delref(&self.archive);
    }
}

/// phar_entry_object
struct EntryObject {
    phar: Rc<Phar>,
    archive: ArchiveRef,
    entry: EntryRef,
    /// It is gone after `__destruct()`.
    gone: Cell<bool>,
}

impl EntryObject {
    fn release(&self) {
        if self.gone.replace(true) || self.entry.borrow().is_temp_dir {
            return;
        }
        {
            let mut e = self.entry.borrow_mut();
            e.fileinfo_lock_count = e.fileinfo_lock_count.saturating_sub(1);
        }
        self.phar.archive_delref(&self.archive);
    }
}

impl Drop for EntryObject {
    fn drop(&mut self) {
        self.release();
    }
}

/// phar_spl_foreign_clone. (A clone of a PharFileInfo has no entry.)
fn clone_archive(_: &mut dyn Host, src: &ObjectHandle, dst: &ObjectHandle) -> Result<(), Thrown> {
    if let Some(src) = object_handlers::payload_of::<ArchiveObject>(src) {
        src.archive.borrow_mut().refcount += 1;
        let copy = ArchiveObject {
            phar: src.phar.clone(),
            archive: src.archive.clone(),
            build: RefCell::default(),
        };
        object_handlers::set_payload(dst, Rc::new(copy));
    }
    Ok(())
}

static HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::Custom(clone_archive),
    ..ObjectHandlers::STD
};

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "Phar",
        handlers: &HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "PharData",
        handlers: &HANDLERS,
        create_object: true,
    },
];

fn bytes(v: &Value) -> Vec<u8> {
    conv::to_string_bytes(&deref(v))
}

/// The argument `i`; none for null.
fn given(args: &[Value], i: usize) -> Option<Value> {
    args.get(i).map(deref).filter(|v| !matches!(v, Value::Null))
}

fn string(args: &[Value], i: usize) -> Vec<u8> {
    args.get(i).map(bytes).unwrap_or_default()
}

fn int(args: &[Value], i: usize) -> i64 {
    args.get(i).map_or(0, |v| conv::to_int(&deref(v)))
}

fn list(items: impl IntoIterator<Item = Value>) -> Value {
    let mut a = PhpArray::new();
    for item in items {
        a.push(item);
    }
    Value::Array(a)
}

/// The mode of a new entry whose contents come from no file.
fn unmasked(flags: u32) -> u32 {
    flags & !virtual_cwd::umask()
}

/// `error ? ": " : ""` and the like
fn because(sep: &str, why: &str) -> String {
    match why {
        "" => String::new(),
        why => format!("{sep}{why}"),
    }
}

/// `__phar_archive(object $this, string $class, string $method, array
/// $args)`: a method of Phar or PharData.
pub(super) fn fn_archive(host: &mut dyn Host, args: &[Value]) -> Done {
    let class = String::from_utf8_lossy(&bytes(&args[1])).into_owned();
    let method = String::from_utf8_lossy(&bytes(&args[2])).into_owned();
    let rest: Vec<Value> = match deref(&args[3]) {
        Value::Array(a) => a.iter().map(|(_, v)| v.clone()).collect(),
        _ => Vec::new(),
    };
    let phar = super::globals()?;
    phar.sync();
    let done = match method.as_str() {
        "__construct" => construct(host, &phar, &args[0], class == "PharData", &rest),
        _ => match object_handlers::payload::<ArchiveObject>(&deref(&args[0])) {
            None => Err(bad_call(
                "Cannot call method on an uninitialized Phar object",
            )),
            Some(object) => {
                let call = Call {
                    phar: &phar,
                    object: &object,
                    p: &object.archive,
                    class: &class,
                };
                call.method(host, &method, &rest)
            }
        },
    };
    // (a build is several calls)
    let name = match method.as_str() {
        "build" => string(&rest, 0),
        "built" | "building" => string(&rest, 0),
        "extract" | "extracted" => b"extractTo".to_vec(),
        _ => method.trim_start_matches('_').as_bytes().to_vec(),
    };
    let name = match method.as_str() {
        "__construct" => "__construct".to_string(),
        _ => String::from_utf8_lossy(&name).into_owned(),
    };
    crate::flush_stream_diags(host, &format!("{class}::{name}"))?;
    done.map_err(|e| super::with_raw_names(host, e))
}

/// Phar::__construct up to its parent's: the URL that is iterated over.
fn construct(
    host: &mut dyn Host,
    phar: &Rc<Phar>,
    this: &Value,
    is_data: bool,
    args: &[Value],
) -> Done {
    let this = object_handlers::object_of(this)
        .ok_or_else(|| Thrown::error("Error", "Object not initialized"))?;
    if object_handlers::payload_of::<ArchiveObject>(&this).is_some() {
        return Err(bad_call("Cannot call constructor twice"));
    }
    let fname = string(args, 0);
    let alias = given(args, 1).map(|v| bytes(&v));
    let split = phar.split_fname(&fname, u8::from(!is_data), 2).ok();
    let (fname, entry) = match split {
        Some((arch, entry)) => (arch, entry),
        None => (fname, Vec::new()),
    };
    let opened = phar.open_or_create(&fname, alias.as_deref(), is_data);
    let archive = opened.map_err(|why| {
        unexpected(match why.is_empty() {
            true => "Phar creation or opening failed".to_string(),
            false => why,
        })
    })?;
    {
        let mut p = archive.borrow_mut();
        if is_data && p.is_tar && p.is_brandnew && int(args, 2) == ZIP {
            p.is_zip = true;
            p.is_tar = false;
        }
        if is_data != p.is_data {
            return Err(unexpected(match is_data {
                true => "PharData class can only be used for non-executable tar and zip archives",
                false => "Phar class can only be used for executable tar and zip archives",
            }));
        }
        p.refcount += 1;
    }
    let url = [b"phar://", &archive.borrow().fname[..], &entry].concat();
    let object = ArchiveObject {
        phar: phar.clone(),
        archive,
        build: RefCell::default(),
    };
    object_handlers::set_payload(&this, Rc::new(object));
    let _ = host;
    Ok(Value::str(url))
}

struct Call<'a> {
    phar: &'a Rc<Phar>,
    object: &'a ArchiveObject,
    p: &'a ArchiveRef,
    class: &'a str,
}

impl Call<'_> {
    /// Refuses a change of an executable archive when phar.readonly is set.
    fn writable(&self, refuse: impl FnOnce() -> Thrown) -> Result<(), Thrown> {
        match self.phar.readonly() && !self.p.borrow().is_data {
            true => Err(refuse()),
            false => Ok(()),
        }
    }

    fn fname(&self) -> String {
        shown(&self.p.borrow().fname)
    }

    /// phar_flush, and what it says thrown as a `error`.
    fn save(&self, error: fn(String) -> Thrown) -> Result<(), Thrown> {
        saved(self.phar.flush(self.p), error)
    }

    fn method(&self, host: &mut dyn Host, method: &str, args: &[Value]) -> Done {
        let p = self.p;
        Ok(match method {
            "count" => Value::Int(p.borrow().manifest.len() as i64),
            "isFileFormat" => Value::Bool(match int(args, 0) {
                TAR => p.borrow().is_tar,
                ZIP => p.borrow().is_zip,
                PHAR => !p.borrow().is_tar && !p.borrow().is_zip,
                _ => return Err(exception("Unknown file format specified")),
            }),
            "isCompressed" => match p.borrow().flags {
                f if f & WHOLE_GZ != 0 => Value::Int(COMPRESSED_GZ.into()),
                f if f & WHOLE_BZ2 != 0 => Value::Int(COMPRESSED_BZ2.into()),
                _ => Value::Bool(false),
            },
            "isWritable" => {
                let (writeable, brandnew, fname) = {
                    let p = p.borrow();
                    (p.is_writeable, p.is_brandnew, p.fname.clone())
                };
                let mode = || self.phar.stat_path(&fname).map(|st| st.mode);
                Value::Bool(writeable && mode().map_or(brandnew, |mode| mode & 0o222 != 0))
            }
            "getAlias" => match &p.borrow().alias {
                Some(alias) => Value::str(alias.clone()),
                None => Value::Null,
            },
            "getPath" => Value::str(p.borrow().fname.clone()),
            "getVersion" => Value::str(p.borrow().version.clone()),
            "startBuffering" => {
                p.borrow_mut().donotflush = true;
                Value::Null
            }
            "isBuffering" => Value::Bool(p.borrow().donotflush),
            "stopBuffering" => {
                self.writable(|| unexpected(NOT_WRITTEN))?;
                p.borrow_mut().donotflush = false;
                self.save(exception)?;
                Value::Null
            }
            "getSignature" => signature(&p.borrow()),
            "getModified" => Value::Bool(p.borrow().is_modified),
            "getStub" => return self.stub(),
            "hasMetadata" => Value::Bool(p.borrow().metadata.has_data()),
            "getMetadata" => {
                let meta = p.borrow().metadata.clone();
                return metadata(host, &meta, args, self.class, "Phar::getMetadata");
            }
            "setMetadata" => {
                self.writable(|| bad_call(READONLY))?;
                let meta = super::metadata(host, given(args, 0).unwrap_or(Value::Null))?;
                let old = std::mem::replace(&mut p.borrow_mut().metadata, meta);
                drop(old);
                p.borrow_mut().is_modified = true;
                self.save(exception)?;
                Value::Null
            }
            "delMetadata" => {
                self.writable(|| bad_call(READONLY))?;
                if p.borrow().metadata.has_data() {
                    let old = std::mem::take(&mut p.borrow_mut().metadata);
                    drop(old);
                    p.borrow_mut().is_modified = true;
                    self.save(exception)?;
                }
                Value::Bool(true)
            }
            "delete" => return self.delete(&string(args, 0)),
            "setAlias" => return self.set_alias(&string(args, 0)),
            // the checks before Phar::setStub's arguments are looked at
            "checkStub" => {
                self.writable(|| unexpected("Cannot change stub, phar is read-only"))?;
                self.has_stub()?;
                Value::Null
            }
            "setStub" => {
                let stub = string(args, 0);
                saved(self.phar.flush_ex(p, Some(&stub), false), exception)?;
                Value::Bool(true)
            }
            "setDefaultStub" => return self.set_default_stub(args),
            "setSignatureAlgorithm" => {
                self.writable(|| unexpected("Cannot set signature algorithm, phar is read-only"))?;
                let algo = int(args, 0);
                if !matches!(algo, 1..=4 | 0x10..=0x12) {
                    return Err(unexpected("Unknown signature algorithm specified"));
                }
                p.borrow_mut().sig_flags = algo as u32;
                p.borrow_mut().is_modified = true;
                *self.phar.openssl_privatekey.borrow_mut() = given(args, 1).map(|v| bytes(&v));
                self.save(exception)?;
                Value::Null
            }
            "convertToExecutable" | "convertToData" | "compress" | "decompress" => {
                return self.convert(method, args)
            }
            "compressFiles" => {
                self.writable(|| bad_call("Phar is readonly, cannot change compression"))?;
                let comp = int(args, 0);
                if comp != COMPRESSED_GZ.into() && comp != COMPRESSED_BZ2.into() {
                    return Err(bad_call(
                        "Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2",
                    ));
                }
                if p.borrow().is_tar {
                    return Err(bad_call("Cannot compress with Gzip compression, tar archives cannot compress individual files, use compress() to compress the whole archive"));
                }
                self.set_compression(comp as u32)?;
                Value::Null
            }
            "decompressFiles" => {
                self.writable(|| bad_call("Phar is readonly, cannot change compression"))?;
                if !p.borrow().is_tar {
                    self.set_compression(0)?;
                }
                Value::Bool(true)
            }
            "copy" => return self.copy(&string(args, 0), &string(args, 1)),
            "offsetExists" => {
                let name = string(args, 0);
                let p = p.borrow();
                Value::Bool(match p.manifest.get(&name) {
                    Some(e) => !e.borrow().is_deleted && !is_magic(&name),
                    // (only a PharFileInfo can be of a directory)
                    None => int(args, 1) != 0 && p.virtual_dirs.contains(&name),
                })
            }
            "offsetGet" => return self.offset_get(&string(args, 0)),
            "offsetSet" => {
                self.writable(|| bad_call(READONLY))?;
                let name = string(args, 0);
                if name == STUB {
                    return Err(bad_call(format!(
                        "Cannot set stub \".phar/stub.php\" directly in phar \"{}\", use setStub",
                        self.fname()
                    )));
                }
                if name == ALIAS {
                    return Err(bad_call(format!("Cannot set alias \".phar/alias.txt\" directly in phar \"{}\", use setAlias", self.fname())));
                }
                if is_magic(&name) {
                    return Err(bad_call(
                        "Cannot set any files or directories in magic \".phar\" directory",
                    ));
                }
                return self.add_file(args);
            }
            "addFromString" => return self.add_file(args),
            "addFile" => return self.add_path(&string(args, 0), given(args, 1)),
            "offsetUnset" => {
                self.writable(|| bad_call(READONLY))?;
                let entry = p.borrow().manifest.get(&string(args, 0)).cloned();
                if let Some(entry) = entry.filter(|e| !e.borrow().is_deleted) {
                    entry.borrow_mut().is_modified = false;
                    entry.borrow_mut().is_deleted = true;
                    self.save(exception)?;
                }
                Value::Null
            }
            "addEmptyDir" => return self.add_dir(&string(args, 0)),
            "building" => {
                self.writable(|| {
                    unexpected(match string(args, 0) == b"buildFromDirectory" {
                        true => {
                            "Cannot write to archive - write operations restricted by INI setting"
                        }
                        false => NOT_WRITTEN,
                    })
                })?;
                self.object.build.replace(Some(Stream::temp()));
                Value::Null
            }
            "build" => return self.build(host, args),
            "built" => {
                // (without the files, if the iterator threw)
                let fp = self.object.build.take();
                if int(args, 1) != 0 {
                    p.borrow_mut().ufp = fp;
                    self.save(exception)?;
                }
                Value::Null
            }
            // whether phar_build gets to ask for the time of a file
            "buildable" => {
                let (name, file) = (string(args, 0), string(args, 1));
                let there = crate::main::fopen_wrappers::check(host, "", &file, false)
                    .is_ok_and(|ok| ok)
                    && (file.windows(3).any(|w| w == b"://")
                        || crate::main::streams::sys_stat(&file, false).is_some());
                Value::Bool(there && !is_magic(&name))
            }
            // [whether extractTo skips it, whether it is a directory, mode]
            "extracted" => {
                let entry = p.borrow().manifest.get(&string(args, 0)).cloned();
                let Some(entry) = entry else {
                    return Ok(list([Value::Bool(true), Value::Bool(false), Value::Int(0)]));
                };
                let e = entry.borrow();
                let skip = e.is_mounted || is_magic(&e.filename);
                let mode = Value::Int((e.flags & 0o777).into());
                list([Value::Bool(skip), Value::Bool(e.is_dir), mode])
            }
            "entries" => list(named(p).into_iter().map(|(name, _)| Value::str(&name[..]))),
            "extract" => return self.extract(host, args),
            _ => return Err(bad_call(format!("Unknown method {method}"))),
        })
    }

    /// Phar::getStub
    fn stub(&self) -> Done {
        let p = self.p.borrow();
        let unread = || runtime("Unable to read stub");
        let own = p.fp.clone().filter(|_| !p.is_brandnew);
        if !(p.is_tar || p.is_zip) {
            let fp = own.or_else(|| Stream::open(&p.fname)).ok_or_else(unread)?;
            let stub = fp.read(0, p.halt_offset).ok_or_else(unread)?;
            return Ok(Value::str(stub));
        }
        let Some(stub) = p.manifest.get(STUB) else {
            return Ok(Value::str(""));
        };
        let e = stub.borrow();
        let comp = e.flags & COMPRESSED;
        let fp = own.filter(|_| comp == 0);
        let fp = fp.or_else(|| Stream::open(&p.fname)).ok_or_else(|| {
            unexpected(format!(
                "phar error: unable to open phar \"{}\"",
                shown(&p.fname)
            ))
        })?;
        let len = e.uncompressed_filesize as usize;
        if comp == 0 {
            let stub = fp.read(e.offset_abs, len).ok_or_else(unread)?;
            return Ok(Value::str(stub));
        }
        // php seeks after it has put the filter on the file, which that does
        // not allow, and unpacks the archive from its beginning
        let filter = match comp {
            COMPRESSED_GZ => "zlib.inflate",
            _ => "bzip2.decompress",
        };
        let why = format!("Stream filter {filter} is seekable only to start position");
        stream_errors::push_kind(Kind::Docref, crate::E_WARNING, why.into_bytes());
        source::filter_notice(comp);
        Err(unread())
    }

    fn delete(&self, name: &[u8]) -> Done {
        self.writable(|| unexpected(NOT_WRITTEN))?;
        let entry = self.p.borrow().manifest.get(name).cloned();
        let entry = entry.ok_or_else(|| {
            bad_call(format!(
                "Entry {} does not exist and cannot be deleted",
                shown(name)
            ))
        })?;
        if entry.borrow().is_deleted {
            // (not flushed to disk yet)
            return Ok(Value::Bool(true));
        }
        entry.borrow_mut().is_deleted = true;
        entry.borrow_mut().is_modified = true;
        self.p.borrow_mut().is_modified = true;
        self.save(exception)?;
        Ok(Value::Bool(true))
    }

    /// `A Phar $what cannot be set in a plain ... archive`
    fn plain(&self, what: &str) -> Result<(), Thrown> {
        let p = self.p.borrow();
        if !p.is_data {
            return Ok(());
        }
        let kind = if p.is_tar { "tar" } else { "zip" };
        Err(unexpected(format!(
            "A Phar {what} cannot be set in a plain {kind} archive"
        )))
    }

    fn has_stub(&self) -> Result<(), Thrown> {
        self.plain("stub")
    }

    fn set_alias(&self, alias: &[u8]) -> Done {
        self.writable(|| unexpected(NOT_WRITTEN))?;
        self.phar.forget_last();
        self.plain("alias")?;
        if self.p.borrow().own_alias() == alias {
            return Ok(Value::Bool(true));
        }
        let holder = self.phar.alias_map.borrow().get(alias).cloned();
        if let Some(holder) = holder {
            let fname = shown(&holder.borrow().fname);
            if !self.phar.free_alias(&holder) {
                return Err(exception(format!("alias \"{}\" is already used for archive \"{fname}\" and cannot be used for other archives", shown(alias))));
            }
        } else if !alias_ok(alias) {
            return Err(unexpected(format!(
                "Invalid alias \"{}\" specified for phar \"{}\"",
                shown(alias),
                self.fname()
            )));
        }
        let (old, old_temp) = {
            let mut p = self.p.borrow_mut();
            let old = p.alias.take();
            let temp = std::mem::replace(&mut p.is_temporary_alias, false);
            p.alias = (!alias.is_empty()).then(|| alias.to_vec());
            (old, temp)
        };
        let known = old.as_ref().filter(|old| !old.is_empty());
        let known = known.and_then(|old| self.phar.alias_map.borrow_mut().remove(old));
        if let Err(why) = self.save(exception) {
            if let (Some(old), Some(_)) = (&old, known) {
                let mut map = self.phar.alias_map.borrow_mut();
                map.insert(old.clone(), self.p.clone());
            }
            let mut p = self.p.borrow_mut();
            p.alias = old;
            p.is_temporary_alias = old_temp;
            return Err(why);
        }
        let mut map = self.phar.alias_map.borrow_mut();
        map.entry(alias.to_vec()).or_insert_with(|| self.p.clone());
        Ok(Value::Bool(true))
    }

    fn set_default_stub(&self, args: &[Value]) -> Done {
        self.has_stub()?;
        let (index, web) = (given(args, 0), given(args, 1));
        let own = self.p.borrow().is_tar || self.p.borrow().is_zip;
        if own && (index.is_some() || web.is_some()) {
            let arg = match index {
                Some(_) => "#1 ($index)",
                None => "#2 ($webIndex)",
            };
            return Err(Thrown::error("ValueError", format!("{}::setDefaultStub(): Argument {arg} must be null for a tar- or zip-based phar stub, string given", self.class)));
        }
        if self.phar.readonly() {
            return Err(unexpected("Cannot change stub: phar.readonly=1"));
        }
        let stub = match own {
            true => None,
            false => Some(default_stub(index, web).map_err(unexpected)?),
        };
        let done = self.phar.flush_ex(self.p, stub.as_deref(), true);
        saved(done, exception)?;
        Ok(Value::Bool(true))
    }

    /// pharobj_set_compression, and the flush after it.
    fn set_compression(&self, comp: u32) -> Result<(), Thrown> {
        let entries = self.p.borrow().entries();
        for entry in &entries {
            let (skip, current) = {
                let e = entry.borrow();
                (e.is_deleted || e.is_dir, e.flags & COMPRESSED)
            };
            // phar_flush() would otherwise copy the old compressed bytes as
            // the new contents
            if !skip && current != 0 && current != comp {
                let opened = self.phar.open_entry_fp(self.p, entry, false);
                opened.map_err(bad_call)?;
            }
        }
        for entry in &entries {
            let mut e = entry.borrow_mut();
            if !e.is_deleted && e.flags & COMPRESSED != comp {
                e.old_flags = e.flags;
                e.flags = e.flags & !COMPRESSED | comp;
                e.is_modified = true;
            }
        }
        self.p.borrow_mut().is_modified = true;
        self.save(bad_call)
    }

    fn copy(&self, from: &[u8], to: &[u8]) -> Done {
        let (f, t) = (shown(from), shown(to));
        self.writable(|| unexpected(format!("Cannot copy \"{f}\" to \"{t}\", phar is read-only")))?;
        let refuse = |why: &str| {
            Err(unexpected(format!(
                "file \"{f}\" cannot be copied to file \"{t}\", {why} {}",
                self.fname()
            )))
        };
        if is_magic(from) {
            return refuse("cannot copy Phar meta-file in");
        }
        if is_magic(to) {
            return refuse("cannot copy to Phar meta-file in");
        }
        let get = |name: &[u8]| {
            let entry = self.p.borrow().manifest.get(name).cloned();
            entry.filter(|e| !e.borrow().is_deleted)
        };
        let Some(old) = get(from) else {
            return refuse("file does not exist in");
        };
        if get(to).is_some() {
            return refuse("file must not already exist in phar");
        }
        if let Err(why) = path_check(to) {
            return Err(unexpected(format!("file \"{t}\" contains invalid characters {why}, cannot be copied from \"{f}\" in phar {}", self.fname())));
        }
        let mut new = old.borrow().clone();
        new.filename = to.to_vec();
        new.fp_refcount = 0;
        if new.fp_type != FpType::Fp {
            let copied = self.phar.copy_entry_fp(self.p, &old, &mut new);
            copied.map_err(exception)?;
        }
        {
            let mut p = self.p.borrow_mut();
            p.manifest.add(to, Rc::new(RefCell::new(new)));
            p.is_modified = true;
        }
        self.save(exception)?;
        Ok(Value::Bool(true))
    }

    /// Phar::offsetGet: the URL of a new PharFileInfo.
    fn offset_get(&self, name: &[u8]) -> Done {
        if let Err(why) = self.phar.entry_info(self.p, name, Dir::Any, false) {
            return Err(bad_call(format!(
                "Entry {} does not exist{}",
                shown(name),
                because(", ", &why)
            )));
        }
        if name == STUB {
            return Err(bad_call(format!(
                "Cannot get stub \".phar/stub.php\" directly in phar \"{}\", use getStub",
                self.fname()
            )));
        }
        if name == ALIAS {
            return Err(bad_call(format!(
                "Cannot get alias \".phar/alias.txt\" directly in phar \"{}\", use getAlias",
                self.fname()
            )));
        }
        if is_magic(name) {
            return Err(bad_call(
                "Cannot directly get any files or directories in magic \".phar\" directory",
            ));
        }
        let url = [b"phar://", &self.p.borrow().fname[..], b"/", name].concat();
        Ok(Value::str(url))
    }

    /// phar_add_file with the arguments name, contents (none for a stream
    /// that is none) and the mode of the file that they are from.
    fn add_file(&self, args: &[Value]) -> Done {
        let mode = given(args, 2).map(|v| conv::to_int(&v) as u32);
        let contents = given(args, 1).map(|v| bytes(&v));
        self.add(&string(args, 0), mode, |fp| {
            let contents = contents.ok_or(())?;
            fp.write_noting(fp.len(), &contents).map_err(|_| ())?;
            Ok(contents.len())
        })
    }

    fn add(
        &self,
        name: &[u8],
        mode: Option<u32>,
        fill: impl FnOnce(&Stream) -> Result<usize, ()>,
    ) -> Done {
        if is_magic(name) {
            return Err(bad_call(
                "Cannot create any files in magic \".phar\" directory",
            ));
        }
        let fname = self.p.borrow().fname.clone();
        let made = self.phar.get_or_create_entry_data(
            &fname,
            name,
            Open::mode(b"w+b"),
            Dir::No,
            true,
            now(),
        );
        let data = made.map_err(|why| {
            bad_call(format!(
                "Entry {} does not exist and cannot be created{}",
                s(name),
                because(": ", &why)
            ))
        })?;
        let filled = match &data.fp {
            Some(fp) => fill(fp).map(Some),
            None => Ok(None),
        };
        match filled {
            Ok(None) => {}
            Ok(Some(len)) => {
                let mut e = data.entry.borrow_mut();
                e.uncompressed_filesize = len as u32;
                e.compressed_filesize = len as u32;
            }
            Err(()) => {
                self.phar.entry_delref(data);
                return Err(bad_call(format!(
                    "Entry {} could not be written to",
                    s(name)
                )));
            }
        }
        {
            let mut e = data.entry.borrow_mut();
            e.flags = mode.map_or_else(|| unmasked(e.flags), |mode| mode & 0o777);
        }
        self.phar.entry_delref(data);
        self.save(exception)?;
        Ok(Value::Null)
    }

    /// Phar::addFile; false for what the prelude has to open.
    fn add_path(&self, file: &[u8], name: Option<Value>) -> Done {
        if file.windows(3).any(|w| w == b"://") || file.starts_with(b"data:") {
            return Ok(Value::Bool(false));
        }
        if !crate::main::fopen_wrappers::check_queued(file, true) {
            return Err(runtime(format!("phar error: unable to open file \"{}\" to add to phar archive, open_basedir restrictions prevent this", shown(file))));
        }
        let Some((fp, mode)) = open_plain(file) else {
            let there = crate::main::streams::sys_stat(file, false);
            if let Some(st) = there.as_ref().filter(|st| st.is_dir) {
                // (it opens; copying nothing from it says nothing)
                let name = name.map_or_else(|| file.to_vec(), |v| bytes(&v));
                return self.add(&name, Some(st.mode & 0o777), |_| Ok(0));
            }
            if there.is_some_and(|st| !st.is_regular) {
                return Ok(Value::Bool(false));
            }
            return Err(runtime(format!(
                "phar error: unable to open file \"{}\" to add to phar archive",
                shown(file)
            )));
        };
        let name = name.map_or_else(|| file.to_vec(), |v| bytes(&v));
        self.add(&name, Some(mode), |to| {
            fp.copy(0, fp.len(), to).map_err(|_| ())
        })
    }

    /// Phar::addEmptyDir and phar_mkdir
    fn add_dir(&self, name: &[u8]) -> Done {
        if is_magic(name) {
            return Err(bad_call(
                "Cannot create a directory in magic \".phar\" directory",
            ));
        }
        let fname = self.p.borrow().fname.clone();
        let made = self.phar.get_or_create_entry_data(
            &fname,
            name,
            Open::mode(b"w+b"),
            Dir::Only,
            true,
            now(),
        );
        let data = made.map_err(|why| {
            bad_call(format!(
                "Directory {} does not exist and cannot be created{}",
                shown(name),
                because(": ", &why)
            ))
        })?;
        self.phar.entry_delref(data);
        self.save(exception)?;
        Ok(Value::Null)
    }

    /// The end of phar_build: the method, the iterator's class, the entry's
    /// name, the file, the contents of one that is not a plain file, their
    /// mode, and the time. What the file goes by is returned; false for a
    /// file that the prelude has to open, null for one that is skipped.
    fn build(&self, _: &mut dyn Host, args: &[Value]) -> Done {
        let class = shown(&string(args, 1));
        let name = string(args, 2);
        let file = given(args, 3).map(|v| bytes(&v));
        let mut contents = given(args, 4).map(|v| Stream::of(bytes(&v)));
        let mut mode = given(args, 5).map(|v| conv::to_int(&v) as u32);
        if let (Some(file), None) = (&file, &contents) {
            if !crate::main::fopen_wrappers::check_queued(file, true) {
                return Err(unexpected(format!(
                    "Iterator {class} returned a path \"{}\" that open_basedir prevents opening",
                    s(file)
                )));
            }
            if file.windows(3).any(|w| w == b"://") || file.starts_with(b"data:") {
                return Ok(Value::Bool(false));
            }
            match open_plain(file) {
                Some((fp, perms)) => {
                    contents = Some(fp);
                    mode = Some(perms);
                }
                None if crate::main::streams::sys_stat(file, false)
                    .is_some_and(|st| !st.is_regular) =>
                {
                    return Ok(Value::Bool(false))
                }
                None => {}
            }
        }
        let from = contents.ok_or_else(|| {
            unexpected(format!(
                "Iterator {class} returned a file that could not be opened \"{}\"",
                s(file.as_deref().unwrap_or_default())
            ))
        })?;
        if is_magic(&name) {
            // (silently)
            return Ok(Value::Null);
        }
        let refuse = |why: &str| bad_call(format!("Entry {} cannot be created: {why}", s(&name)));
        let time = match args.get(6).map(deref) {
            None | Some(Value::Null) => now(),
            Some(Value::Int(t)) => {
                u32::try_from(t).map_err(|_| refuse("timestamp is limited to 32-bit"))?
            }
            Some(_) => return Err(refuse("getMTime() must return an int")),
        };
        let fname = self.p.borrow().fname.clone();
        let mode_w = Open::mode(b"w+b");
        let made = self
            .phar
            .get_or_create_entry_data(&fname, &name, mode_w, Dir::No, true, time);
        let data = made.map_err(|why| refuse(&why))?;
        let build = self.object.build.borrow().clone();
        let build = build.ok_or_else(|| refuse(""))?;
        let at = build.len();
        let len = from.copy(0, from.len(), &build).unwrap_or(0);
        {
            let mut e = data.entry.borrow_mut();
            e.fp = None;
            e.fp_type = FpType::Ufp;
            e.offset = at;
            e.offset_abs = at;
            e.flags = mode.map_or_else(|| unmasked(e.flags), |mode| mode & 0o777);
            e.uncompressed_filesize = len as u32;
            e.compressed_filesize = len as u32;
        }
        self.phar.entry_delref(data);
        Ok(match file {
            Some(file) if file.windows(3).any(|w| w == b"://") => Value::str(file),
            Some(file) => Value::str(virtual_cwd::expand_filepath(&file)),
            None => Value::str("[stream]"),
        })
    }

    /// The end of phar_extract_file: the entry `$name` as the file `$to`, or
    /// with null for that its contents; what is wrong, as a string in an
    /// array.
    fn extract(&self, _: &mut dyn Host, args: &[Value]) -> Done {
        let name = string(args, 0);
        let entry = self.p.borrow().manifest.get(&name).cloned();
        let Some(entry) = entry else {
            return Ok(Value::Null);
        };
        let shown_name = s(&entry.borrow().filename);
        let to = given(args, 1).map(|v| bytes(&v));
        let wrong = |why: String| Ok(list([Value::str(raw(&limited(why)))]));
        let full = s(&to.clone().unwrap_or_default());
        let file = match &to {
            None => None,
            Some(to) => match super::native::create(to) {
                Some(file) => Some(file),
                None => {
                    return wrong(format!(
                        "Cannot extract \"{shown_name}\", could not open for writing \"{full}\""
                    ))
                }
            },
        };
        let packed = {
            let e = entry.borrow();
            e.fp_type == FpType::Fp && e.flags & COMPRESSED != 0
        };
        if packed || self.phar.get_efp(self.p, &entry, false).is_none() {
            if let Err(why) = self.phar.open_entry_fp(self.p, &entry, true) {
                return wrong(format!(
                    "Cannot extract \"{shown_name}\" to \"{full}\", unable to open internal file pointer{}",
                    because(": ", &why)
                ));
            }
        }
        let from = self.phar.seek_efp(self.p, &entry, false);
        let fp = self.phar.get_efp(self.p, &entry, false);
        let Some((from, fp)) = from.zip(fp) else {
            return wrong(format!("Cannot extract \"{shown_name}\" to \"{full}\", unable to seek internal file pointer"));
        };
        let size = entry.borrow().uncompressed_filesize as usize;
        let Some((file, to)) = file.zip(to) else {
            return Ok(Value::str(fp.read_some(from, size)));
        };
        if fp.copy(from, size, &file).is_err() {
            return wrong(format!(
                "Cannot extract \"{shown_name}\" to \"{full}\", copying contents failed"
            ));
        }
        drop(file);
        let mode = entry.borrow().flags & 0o777;
        let path = virtual_cwd::c_path(&to);
        let set =
            path.is_some_and(|p| unsafe { libc::chmod(p.as_ptr(), mode as libc::mode_t) } == 0);
        if !set {
            return wrong(format!(
                "Cannot extract \"{shown_name}\" to \"{full}\", setting file permissions failed"
            ));
        }
        Ok(Value::Null)
    }

    /// Phar::convertToExecutable, convertToData, compress and decompress up
    /// to the new object: the file of the archive that it is of, and whether
    /// that is a data archive; null if there is none.
    fn convert(&self, method: &str, args: &[Value]) -> Done {
        let (is_tar, is_zip, flags) = {
            let p = self.p.borrow();
            (p.is_tar, p.is_zip, p.flags & WHOLE)
        };
        const COMPRESSION: &str =
            "Unknown compression specified, please pass one of Phar::GZ or Phar::BZ2";
        let gz = i64::from(COMPRESSED_GZ);
        let bz2 = i64::from(COMPRESSED_BZ2);
        if matches!(method, "compress" | "decompress") {
            self.writable(|| {
                unexpected(format!("Cannot {method} phar archive, phar is read-only"))
            })?;
            if is_zip {
                return Err(unexpected(format!(
                    "Cannot {method} zip-based archives with whole-archive compression"
                )));
            }
            let (comp, ext) = match method {
                "compress" => (int(args, 0), given(args, 1)),
                _ => (0, given(args, 0)),
            };
            if comp != 0 && comp != gz && comp != bz2 {
                return Err(bad_call(COMPRESSION));
            }
            let format = if is_tar { TAR } else { PHAR };
            return self.convert_to_other(format, ext, (comp as u32) << 8);
        }
        let data = method == "convertToData";
        if !data && self.phar.readonly() {
            return Err(unexpected(
                "Cannot write out executable phar archive, phar is read-only",
            ));
        }
        let format = match given(args, 0).map_or(SAME, |v| conv::to_int(&v)) {
            SAME | 0 if is_tar => TAR,
            SAME | 0 if is_zip => ZIP,
            SAME | 0 => PHAR,
            format => format,
        };
        if data && format == PHAR {
            return Err(unexpected(
                "Cannot write out data phar archive, use Phar::TAR or Phar::ZIP",
            ));
        }
        if !matches!(format, PHAR | TAR | ZIP) {
            return Err(bad_call(match data {
                true => "Unknown file format specified, please pass one of Phar::TAR or Phar::ZIP",
                false => "Unknown file format specified, please pass one of Phar::PHAR, Phar::TAR or Phar::ZIP",
            }));
        }
        let flags = match given(args, 1).map_or(SAME, |v| conv::to_int(&v)) {
            SAME => flags,
            0 => 0,
            comp if (comp == gz || comp == bz2) && format == ZIP => {
                let name = if comp == gz { "gzip" } else { "bz2" };
                return Err(bad_call(format!("Cannot compress entire archive with {name}, zip archives do not support whole-archive compression")));
            }
            comp if comp == gz || comp == bz2 => (comp as u32) << 8,
            _ => return Err(bad_call(COMPRESSION)),
        };
        let was = std::mem::replace(&mut self.p.borrow_mut().is_data, data);
        let done = self.convert_to_other(format, given(args, 2), flags);
        self.p.borrow_mut().is_data = was;
        done
    }

    /// phar_convert_to_other
    fn convert_to_other(&self, format: i64, ext: Option<Value>, flags: u32) -> Done {
        self.phar.forget_last();
        let fp = Stream::temp();
        let mut new = {
            let source = self.p.borrow();
            Archive {
                flags,
                is_data: source.is_data && format != PHAR,
                is_tar: format == TAR,
                is_zip: format == ZIP,
                fp: Some(fp.clone()),
                fname: source.fname.clone(),
                is_temporary_alias: source.is_temporary_alias,
                alias: source.alias.clone(),
                metadata: source.metadata.clone(),
                ..Archive::default()
            }
        };
        // each file's uncompressed contents go to a temporary file
        for (name, entry) in named(self.p) {
            let copy: EntryRef = Rc::new(RefCell::new(entry.borrow().clone()));
            let linked = {
                let e = entry.borrow();
                e.symlink.is_some() || e.tmp.is_some()
            };
            if !linked {
                self.copy_file_contents(&copy, &fp)?;
            }
            let mut e = copy.borrow().clone();
            e.fp = None;
            e.is_zip = new.is_zip;
            e.is_tar = new.is_tar;
            if e.is_tar {
                e.tar_type = if e.is_dir { b'5' } else { b'0' };
            }
            // (the header offset is only used for unmodified zips)
            e.header_offset = 0;
            e.is_modified = true;
            e.old_flags = e.flags & !COMPRESSED;
            // (its counts of users are copied too, and stay)
            e.set_inode(&new.fname);
            new.add_virtual_dirs(&name);
            new.manifest.add(&name, Rc::new(RefCell::new(e)));
        }
        let new = Rc::new(RefCell::new(new));
        let ext = ext.map(|v| bytes(&v));
        let made = self.rename_archive(new, ext.as_deref())?;
        let p = made.borrow();
        Ok(list([Value::str(p.fname.clone()), Value::Bool(p.is_data)]))
    }

    /// phar_copy_file_contents
    fn copy_file_contents(&self, entry: &EntryRef, fp: &Stream) -> Result<(), Thrown> {
        let refuse = |what: &str, why: &str| {
            unexpected(format!(
                "Cannot convert phar archive \"{}\", unable to {what} entry \"{}\" contents{}",
                self.fname(),
                shown(&entry.borrow().filename),
                because(": ", why)
            ))
        };
        let opened = self.phar.open_entry_fp(self.p, entry, true);
        opened.map_err(|why| refuse("open", &why))?;
        let size = entry.borrow().uncompressed_filesize as usize;
        let at = fp.len();
        if size != 0 {
            let from = self.phar.seek_efp(self.p, entry, false);
            let efp = self.phar.get_efp(self.p, entry, false);
            let copied = from.zip(efp).map(|(from, efp)| efp.copy(from, size, fp));
            if !matches!(copied, Some(Ok(_))) {
                return Err(refuse("copy", ""));
            }
        }
        let mut e = entry.borrow_mut();
        e.fp_type = FpType::Fp;
        e.offset = at;
        Ok(())
    }

    /// phar_rename_archive: the converted archive `phar` in a file next to
    /// the old one, with the extension `ext`; the archive that it is.
    fn rename_archive(&self, phar: ArchiveRef, ext: Option<&[u8]>) -> Result<ArchiveRef, Thrown> {
        const EXTENSIONS: [&[u8]; 12] = [
            b".phar.tar.bz2",
            b".phar.tar.gz",
            b".phar.php",
            b".phar.bz2",
            b".phar.zip",
            b".phar.tar",
            b".phar.gz",
            b".tar.bz2",
            b".tar.gz",
            b".phar",
            b".tar",
            b".zip",
        ];
        let (is_data, old) = {
            let p = phar.borrow();
            (p.is_data, p.fname.clone())
        };
        let kind = if is_data { "data phar" } else { "phar" };
        let ext = match ext {
            Some(ext) => match path_check(ext) {
                Ok(ext) => ext.to_vec(),
                Err(_) => {
                    return Err(bad_call(format!(
                        "{kind} converted from \"{}\" has invalid extension {}",
                        shown(&old),
                        s(ext)
                    )))
                }
            },
            None => {
                let p = phar.borrow();
                let comp = match p.flags {
                    WHOLE_GZ if !p.is_zip => ".gz",
                    WHOLE_BZ2 if !p.is_zip => ".bz2",
                    _ => "",
                };
                let own = match (p.is_zip, p.is_tar) {
                    (true, _) => "zip",
                    (_, true) => "tar",
                    _ => "",
                };
                let name = match (is_data, own) {
                    (true, own) => own.to_string(),
                    (_, "") => "phar".to_string(),
                    (_, own) => format!("phar.{own}"),
                };
                format!("{name}{comp}").into_bytes()
            }
        };
        let base = old.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
        let (dir, name) = old.split_at(base);
        let known = EXTENSIONS
            .iter()
            .find(|ext| name.len() > ext.len() && name.ends_with(ext));
        let end = match known {
            Some(ext) => name.len() - ext.len(),
            None => {
                let dot = name.iter().rposition(|&b| b == b'.');
                dot.unwrap_or(name.len())
            }
        };
        let ext = ext.strip_prefix(b".").unwrap_or(&ext);
        let new = [dir, &name[..end], b".", ext].concat();
        {
            let mut p = phar.borrow_mut();
            p.fname.clone_from(&new);
            p.ext = Some(new.len() - ext.len() - 1);
        }
        let shown_new = shown(&new);
        let known = self.phar.fname_map.borrow().get(&new).cloned();
        let reused = known.is_some();
        let phar = match known {
            None => phar,
            Some(open) if phar.borrow().manifest.is_empty() => {
                {
                    let mut to = open.borrow_mut();
                    let mut p = phar.borrow_mut();
                    to.is_tar = p.is_tar;
                    to.is_zip = p.is_zip;
                    to.is_data = p.is_data;
                    to.flags = p.flags;
                    to.fp = p.fp.take();
                    to.refcount += 1;
                }
                open
            }
            Some(_) => return Err(bad_call(format!("Unable to add newly converted phar \"{shown_new}\" to the list of phars, a phar with that name already exists"))),
        };
        // (php looks for the old file when it takes an archive that is open)
        let file = if reused { &old } else { &new };
        let checked = || {
            if self.phar.stat_path(file).is_some() {
                return Err(bad_call(format!(
                    "phar \"{}\" exists and must be unlinked prior to conversion",
                    shown(file)
                )));
            }
            match self.phar.detect_ext(file, u8::from(!is_data), 1, true) {
                Ext::Found(from, _) => Ok(from),
                _ => Err(bad_call(format!(
                    "{kind} \"{}\" has invalid extension {}",
                    shown(&phar.borrow().fname),
                    s(ext)
                ))),
            }
        };
        let from = match checked() {
            Ok(from) => from,
            Err(why) => {
                if reused {
                    phar.borrow_mut().refcount -= 1;
                }
                return Err(why);
            }
        };
        if !reused {
            let mut p = phar.borrow_mut();
            p.ext = Some(from);
            if is_data || p.is_temporary_alias {
                p.alias = None;
            } else if p.alias.is_some() {
                p.alias = Some(new.clone());
                p.is_temporary_alias = true;
                let mut map = self.phar.alias_map.borrow_mut();
                map.insert(new.clone(), phar.clone());
            }
            drop(p);
            let mut map = self.phar.fname_map.borrow_mut();
            map.update(&new, phar.clone());
        }
        if let Err(why) = saved(self.phar.flush_ex(&phar, None, true), bad_call) {
            self.phar.close(&new);
            return Err(why);
        }
        Ok(phar)
    }
}

fn saved(done: Result<bool, Why>, error: fn(String) -> Thrown) -> Result<(), Thrown> {
    match done {
        Err(why) if !why.is_empty() => Err(error(why)),
        _ => Ok(()),
    }
}

/// A plain file and its permissions.
fn open_plain(file: &[u8]) -> Option<(Fp, u32)> {
    let fp = Stream::open(file)?;
    let mode = crate::main::streams::sys_stat(file, false)?.mode;
    Some((fp, mode & 0o777))
}

/// phar_create_default_stub
pub(super) fn default_stub(index: Option<Value>, web: Option<Value>) -> Result<Vec<u8>, String> {
    let mut names = [b"index.php".to_vec(), b"index.php".to_vec()];
    for (i, (name, what)) in [(index, "filename"), (web, "web filename")]
        .into_iter()
        .enumerate()
    {
        let Some(name) = name.map(|v| bytes(&v)) else {
            continue;
        };
        if name.len() > 400 {
            return Err(format!("Illegal {what} passed in for stub creation, was {} characters long, and only 400 or less is allowed", name.len()));
        }
        names[i] = name;
    }
    Ok(super::default_stub(&names[0], &names[1]))
}

/// Phar::getSignature
fn signature(phar: &Archive) -> Value {
    let Some(hash) = &phar.signature else {
        return Value::Bool(false);
    };
    let kind = match phar.sig_flags {
        0x0001 => "MD5".to_string(),
        0x0002 => "SHA-1".to_string(),
        0x0003 => "SHA-256".to_string(),
        0x0004 => "SHA-512".to_string(),
        0x0010 => "OpenSSL".to_string(),
        0x0011 => "OpenSSL_SHA256".to_string(),
        0x0012 => "OpenSSL_SHA512".to_string(),
        kind => format!("Unknown ({kind})"),
    };
    let mut a = PhpArray::new();
    a.insert(ArrayKey::from_bytes(b"hash"), Value::str(hash.clone()));
    a.insert(ArrayKey::from_bytes(b"hash_type"), Value::str(kind));
    Value::Array(a)
}

/// phar_metadata_tracker_unserialize_or_copy with the options in `args`;
/// `name` is the method php names in errors about them.
fn metadata(host: &mut dyn Host, meta: &Meta, args: &[Value], class: &str, name: &str) -> Done {
    let options = match given(args, 0) {
        Some(Value::Array(a)) if !a.is_empty() => Some(Value::Array(a)),
        _ => None,
    };
    if let (Some(val), None) = (&meta.val, &options) {
        return Ok(val.clone());
    }
    let Some(data) = &meta.str else {
        return Ok(Value::Null);
    };
    let method = format!("{class}::getMetadata");
    let options = options.unwrap_or_else(|| Value::Array(PhpArray::new()));
    let args = [Value::str(&data[..]), options];
    crate::ext::standard::var::unserialize_with_options(host, &args, &method, name)
}

// --- PharFileInfo ------------------------------------------------------------

/// `__phar_entry(object $this, string $method, array $args)`: a method of
/// PharFileInfo.
pub(super) fn fn_entry(host: &mut dyn Host, args: &[Value]) -> Done {
    let method = String::from_utf8_lossy(&bytes(&args[1])).into_owned();
    let rest: Vec<Value> = match deref(&args[2]) {
        Value::Array(a) => a.iter().map(|(_, v)| v.clone()).collect(),
        _ => Vec::new(),
    };
    let phar = super::globals()?;
    phar.sync();
    let object = object_handlers::payload::<EntryObject>(&deref(&args[0]));
    let object = object.filter(|o| !o.gone.get());
    let done = match (method.as_str(), object) {
        ("__construct", object) => construct_entry(&phar, &args[0], object.is_some(), &rest),
        ("__destruct", object) => {
            if let Some(object) = object {
                object.release();
            }
            Ok(Value::Null)
        }
        (_, None) => Err(bad_call(
            "Cannot call method on an uninitialized PharFileInfo object",
        )),
        (method, Some(object)) => entry_method(host, &object, method, &rest),
    };
    crate::flush_stream_diags(host, &format!("PharFileInfo::{method}"))?;
    done.map_err(|e| super::with_raw_names(host, e))
}

fn construct_entry(phar: &Rc<Phar>, this: &Value, twice: bool, args: &[Value]) -> Done {
    if twice {
        return Err(bad_call("Cannot call constructor twice"));
    }
    let url = string(args, 0);
    let split = match url.starts_with(b"phar://") {
        true => phar.split_fname(&url, 2, 0).ok(),
        false => None,
    };
    let (arch, name) = split.ok_or_else(|| {
        runtime(format!(
            "'{}' is not a valid phar archive URL (must have at least phar://filename.phar)",
            s(&url)
        ))
    })?;
    let archive = phar.open_filename(&arch, None, true).map_err(|why| {
        runtime(format!(
            "Cannot open phar file '{}'{}",
            s(&url),
            because(": ", &why)
        ))
    })?;
    let entry = phar
        .entry_info(&archive, &name, Dir::Any, true)
        .map_err(|why| {
            runtime(format!(
                "Cannot access phar file entry '{}' in archive '{}'{}",
                shown(&name),
                shown(&arch),
                because(", ", &why)
            ))
        })?;
    if !entry.borrow().is_temp_dir {
        entry.borrow_mut().fileinfo_lock_count += 1;
        archive.borrow_mut().refcount += 1;
    }
    let object = EntryObject {
        phar: phar.clone(),
        archive,
        entry,
        gone: Cell::new(false),
    };
    if let Some(this) = object_handlers::object_of(this) {
        object_handlers::set_payload(&this, Rc::new(object));
    }
    Ok(Value::Null)
}

fn entry_method(host: &mut dyn Host, object: &EntryObject, method: &str, args: &[Value]) -> Done {
    let EntryObject {
        phar,
        archive: p,
        entry,
        ..
    } = object;
    let flags = entry.borrow().flags;
    let readonly = || phar.readonly() && !p.borrow().is_data;
    let name = || shown(&entry.borrow().filename);
    let fname = || shown(&p.borrow().fname);
    let save = || {
        p.borrow_mut().is_modified = true;
        entry.borrow_mut().is_modified = true;
        saved(phar.flush(p), exception)
    };
    let temp = |what: &str| {
        match entry.borrow().is_temp_dir {
        true => Err(bad_call(format!("Phar entry is a temporary directory (not an actual entry in the archive), cannot {what} metadata"))),
        false => Ok(()),
    }
    };
    Ok(match method {
        "getCompressedSize" => Value::Int(entry.borrow().compressed_filesize.into()),
        "isCompressed" => Value::Bool(
            flags
                & match given(args, 0).map(|v| conv::to_int(&v)) {
                    None | Some(SAME) => COMPRESSED,
                    Some(c) if c == COMPRESSED_GZ.into() => COMPRESSED_GZ,
                    Some(c) if c == COMPRESSED_BZ2.into() => COMPRESSED_BZ2,
                    _ => return Err(bad_call("Unknown compression type specified")),
                }
                != 0,
        ),
        "getCRC32" => {
            let e = entry.borrow();
            if e.is_dir {
                return Err(bad_call("Phar entry is a directory, does not have a CRC"));
            }
            if !e.is_crc_checked {
                return Err(bad_call("Phar entry was not CRC checked"));
            }
            Value::Int(e.crc32.into())
        }
        "isCRCChecked" => Value::Bool(entry.borrow().is_crc_checked),
        "getPharFlags" => Value::Int((flags & !(0o777 | COMPRESSED)).into()),
        "chmod" => {
            if entry.borrow().is_temp_dir {
                return Err(bad_call(format!("Phar entry \"{}\" is a temporary directory (not an actual entry in the archive), cannot chmod", name())));
            }
            if readonly() {
                return Err(exception(format!("Cannot modify permissions for file \"{}\" in phar \"{}\", write operations are prohibited", name(), fname())));
            }
            {
                let mut e = entry.borrow_mut();
                e.flags = flags & !0o777 | int(args, 0) as u32 & 0o777;
                e.old_flags = e.flags;
            }
            save()?;
            Value::Null
        }
        "hasMetadata" => Value::Bool(entry.borrow().metadata.has_data()),
        "getMetadata" => {
            let meta = entry.borrow().metadata.clone();
            return metadata(
                host,
                &meta,
                args,
                "PharFileInfo",
                "PharFileInfo::getMetadata",
            );
        }
        "setMetadata" => {
            if readonly() {
                return Err(bad_call(READONLY));
            }
            temp("set")?;
            let meta = super::metadata(host, given(args, 0).unwrap_or(Value::Null))?;
            let old = std::mem::replace(&mut entry.borrow_mut().metadata, meta);
            drop(old);
            save()?;
            Value::Null
        }
        "delMetadata" => {
            if readonly() {
                return Err(bad_call(READONLY));
            }
            temp("delete")?;
            if entry.borrow().metadata.has_data() {
                let old = std::mem::take(&mut entry.borrow_mut().metadata);
                drop(old);
                save()?;
            }
            Value::Bool(true)
        }
        "getContent" => {
            if entry.borrow().is_dir {
                return Err(bad_call(format!(
                    "phar error: Cannot retrieve contents, \"{}\" in phar \"{}\" is a directory",
                    name(),
                    fname()
                )));
            }
            let link = phar.link_source(p, entry);
            let link = link.as_ref().unwrap_or(entry);
            phar.open_entry_fp(p, link, false).map_err(|why| {
                bad_call(format!(
                    "phar error: Cannot retrieve contents, \"{}\" in phar \"{}\": {why}",
                    name(),
                    fname()
                ))
            })?;
            let fp = phar.get_efp(p, link, false).ok_or_else(|| {
                bad_call(format!(
                    "phar error: Cannot retrieve contents of \"{}\" in phar \"{}\"",
                    name(),
                    fname()
                ))
            })?;
            let e: std::cell::Ref<Entry> = link.borrow();
            Value::str(fp.read_some(e.offset, e.uncompressed_filesize as usize))
        }
        "compress" | "decompress" => {
            let comp = match method {
                "compress" => int(args, 0),
                _ => 0,
            };
            if method == "compress" && entry.borrow().is_tar {
                return Err(bad_call("Cannot compress with Gzip compression, not possible with tar-based phar archives"));
            }
            if entry.borrow().is_dir {
                return Err(bad_call(
                    "Phar entry is a directory, cannot set compression",
                ));
            }
            if method == "decompress" && flags & COMPRESSED == 0 {
                return Ok(Value::Bool(true));
            }
            if readonly() {
                return Err(bad_call(match method {
                    "compress" => "Phar is readonly, cannot change compression",
                    _ => "Phar is readonly, cannot decompress",
                }));
            }
            if entry.borrow().is_deleted {
                return Err(bad_call("Cannot compress deleted file"));
            }
            let (from, to) = match flags & COMPRESSED_GZ {
                0 => ("bzip2", "gzip"),
                _ => ("gzip", "bzip2"),
            };
            if method == "compress" {
                if comp != COMPRESSED_GZ.into() && comp != COMPRESSED_BZ2.into() {
                    return Err(bad_call("Unknown compression type specified"));
                }
                if i64::from(flags) & comp != 0 {
                    return Ok(Value::Bool(true));
                }
            }
            if flags & COMPRESSED != 0 {
                phar.open_entry_fp(p, entry, true).map_err(|why| {
                    bad_call(match method {
                        "compress" => format!("phar error: Cannot decompress {from}-compressed file \"{}\" in phar \"{}\" in order to compress with {to}: {why}", name(), fname()),
                        _ => {
                            let from = if from == "gzip" { "gzip" } else { "bz2" };
                            format!("Phar error: Cannot decompress {from}-compressed file \"{}\" in phar \"{}\": {why}", name(), fname())
                        }
                    })
                })?;
            }
            {
                let mut e = entry.borrow_mut();
                e.old_flags = e.flags;
                e.flags = e.flags & !COMPRESSED | comp as u32;
            }
            save()?;
            Value::Bool(true)
        }
        _ => return Err(bad_call(format!("Unknown method {method}"))),
    })
}
