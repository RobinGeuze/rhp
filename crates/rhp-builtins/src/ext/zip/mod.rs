//! The `zip` extension on libzip: a port of ext/zip/php_zip.c and
//! zip_stream.c. `ZipArchive` is declared in PHP ([`prelude`]); its methods
//! call `__zip`, its properties go through `__get`/`__set`/`__isset`/
//! `__unset` to `__zip_prop` (php's read_property, write_property and
//! has_property handlers), and its views through `get_properties_for`. An
//! object's state (php's `ze_zip_object`) is its payload; the open archive
//! (`php_zip_archive`) is shared with the entry streams opened from it. The
//! procedural `zip_*` functions use native resources.

mod archive;
mod procedural;
mod source;
mod stream;
pub(crate) mod sys;

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_double, c_int, c_longlong, c_void, CString};
use std::ptr;
use std::rc::Rc;
use std::sync::OnceLock;

use rhp_values::{ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};

use crate::ext::libxml::ffi;
use crate::zend::object_handlers::{ClassHandlers, CloneObj, ObjectHandlers, PropPurpose};
use crate::{Host, Thrown};

pub use stream::wrappers;

/// `ZipArchive`'s handlers: no clone, the properties' view, and the close
/// of an archive whose object goes.
pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "ZipArchive",
    handlers: &HANDLERS,
    create_object: true,
}];

static HANDLERS: ObjectHandlers = ObjectHandlers {
    get_properties_for: Some(get_properties_for),
    hooks_replace_properties: true,
    foreach_properties: true,
    unset_leaves_hooks: true,
    clone_obj: CloneObj::None,
    dtor_obj_after: Some(object_dtor),
    free_obj_host: Some(|host, obj| object_dtor(host, obj, false)),
    ..ObjectHandlers::STD
};

/// php_zip_object_dtor after the class's `__destruct`: the object gives up
/// its archive, whose close can run callbacks: here, where there is a host.
/// php_zip_object_free_storage does it for an object that was not
/// destructed. The payload's `Drop` closes an archive neither reached,
/// without callbacks.
/// `threw`: `__destruct` did, so no callback runs (zend_call_known_fcc does
/// nothing while an exception is pending), which cancels the close.
fn object_dtor(host: &mut dyn Host, obj: &ObjectHandle, threw: bool) -> Result<(), Thrown> {
    let Some(o) = crate::zend::object_handlers::payload_of::<ZipObject>(obj) else {
        return Ok(());
    };
    let Some(a) = o.archive() else {
        return Ok(());
    };
    // The object and `a`: its archive stays until the close is done, whose
    // callbacks may still reach the object.
    let r = if Rc::strong_count(&a) > 2 {
        Ok(())
    } else {
        a.threw.set(threw);
        close_last(host, None, &a)
    };
    o.archive.borrow_mut().take();
    r
}

/// `php_zip_archive`: an open libzip archive, owned by its `ZipArchive`
/// and by the entry streams opened from it. The last owner closes it.
pub(crate) struct Archive {
    /// Null once closed.
    za: Cell<*mut sys::zip_t>,
    /// The archive's path, which closing it may create (empty for an
    /// archive in a string).
    path: Vec<u8>,
    /// The archive's contents, for one opened from a string (php's
    /// `from_string` and `out_str`).
    out_str: Option<source::Dest>,
    /// Set while the archive is being closed ("Already being closed").
    close: Cell<bool>,
    /// A callback bailed out: no other one runs, and nothing warns.
    bailout_callback: Cell<bool>,
    /// The archive's object is destructed while an exception is pending.
    threw: Cell<bool>,
    progress: RefCell<Option<Value>>,
    cancel: RefCell<Option<Value>>,
}

impl Archive {
    /// php_zip_archive_create
    fn new(za: *mut sys::zip_t, path: Vec<u8>, out_str: Option<source::Dest>) -> Rc<Archive> {
        Rc::new(Archive {
            za: Cell::new(za),
            path,
            out_str,
            close: Cell::new(false),
            bailout_callback: Cell::new(false),
            threw: Cell::new(false),
            progress: RefCell::new(None),
            cancel: RefCell::new(None),
        })
    }

    pub(crate) fn za(&self) -> *mut sys::zip_t {
        self.za.get()
    }

    /// zip_close: libzip writes a new archive with the process's umask;
    /// the request's applies.
    fn zip_close(&self, za: *mut sys::zip_t) -> c_int {
        let close = || unsafe { sys::zip_close(za) };
        if self.path.is_empty() {
            return close();
        }
        crate::zend::virtual_cwd::library_created(&self.path, 0o666, close)
    }
}

impl Drop for Archive {
    /// php_zip_archive_release without a host: callbacks registered on the
    /// archive see no PHP and do nothing; a failed close is discarded
    /// without php's warning.
    fn drop(&mut self) {
        let za = self.za.replace(ptr::null_mut());
        if !za.is_null() && self.zip_close(za) != 0 {
            unsafe { sys::zip_discard(za) };
        }
    }
}

/// php_error_docref from `fname`, the `ZipArchive` method running; with
/// none the message names php's active function (`fclose`, `main`, …).
/// `pending` is whether a callback's exception waits (php's
/// `EG(exception)`): a user error handler is not called then
/// (zend_call_function returns at once), so nothing shows; without one the
/// message is displayed.
fn docref(
    host: &mut dyn Host,
    fname: Option<&str>,
    level: i64,
    msg: &[u8],
    pending: bool,
) -> Result<(), Thrown> {
    if pending && host.user_error_handler_mask() & level != 0 {
        return Ok(());
    }
    match fname {
        Some(f) => host.emit_diagnostic(level, &[f.as_bytes(), b"(): ", msg].concat()),
        None => host.docref_diagnostic(level, msg),
    }
}

/// php_zip_archive_release with a host: the last reference closes the
/// archive while its callbacks can reach PHP, warning as php does when the
/// close fails.
pub(crate) fn release(
    host: &mut dyn Host,
    fname: Option<&str>,
    a: Rc<Archive>,
) -> Result<(), Thrown> {
    if Rc::strong_count(&a) > 1 {
        return Ok(());
    }
    close_last(host, fname, &a)
}

fn close_last(host: &mut dyn Host, fname: Option<&str>, a: &Archive) -> Result<(), Thrown> {
    let za = a.za.get();
    if za.is_null() {
        return Ok(());
    }
    // A re-entrant close() or open() is refused.
    a.close.set(true);
    let (rc, mut thrown) =
        ffi::with_host_keep(host, fname.unwrap_or("Unknown"), || a.zip_close(za));
    if rc != 0 {
        if !a.bailout_callback.get() {
            let mut msg = b"Cannot destroy the zip context: ".to_vec();
            msg.extend_from_slice(unsafe { sys::cstr(sys::zip_strerror(za)) });
            let pending = thrown.is_some() || a.threw.get();
            let warned = docref(host, fname, crate::E_WARNING, &msg, pending);
            thrown = thrown.or(warned.err());
        }
        unsafe { sys::zip_discard(za) };
    }
    a.za.set(ptr::null_mut());
    thrown.map_or(Ok(()), Err)
}

/// What [`zipobj_close`] leaves.
struct Closed {
    success: bool,
    /// The contents of an archive opened from a string.
    out_str: Option<PhpStr>,
    /// What a callback or an error handler threw: php's `EG(exception)`,
    /// which the rest of the method runs under.
    thrown: Option<Thrown>,
}

/// php_zipobj_close: close the object's archive, if it has one, for method
/// `fname`.
fn zipobj_close(host: &mut dyn Host, fname: &str, o: &ZipObject) -> Closed {
    let mut closed = Closed {
        success: false,
        out_str: None,
        thrown: None,
    };
    let Some(a) = o.archive() else {
        *o.filename.borrow_mut() = None;
        return closed;
    };
    let za = a.za.get();
    if !za.is_null() {
        a.close.set(true);
        let (err, mut thrown) = ffi::with_host_keep(host, fname, || a.zip_close(za));
        if err != 0 {
            let msg = unsafe { sys::cstr(sys::zip_strerror(za)) }.to_vec();
            let warned = docref(host, Some(fname), crate::E_WARNING, &msg, thrown.is_some());
            thrown = thrown.or(warned.err());
            // Save the error for the property reader.
            unsafe {
                let e = sys::zip_get_error(za);
                o.err_zip.set(sys::zip_error_code_zip(e));
                o.err_sys.set(sys::zip_error_code_system(e));
                sys::zip_error_fini(e);
                sys::zip_discard(za);
            }
        } else {
            o.err_zip.set(0);
            o.err_sys.set(0);
        }
        closed.success = err == 0;
        closed.thrown = thrown;
    }
    *o.filename.borrow_mut() = None;
    closed.out_str = a.out_str.as_ref().and_then(|d| d.borrow_mut().take());
    a.za.set(ptr::null_mut());
    a.close.set(false);
    a.bailout_callback.set(false);
    o.archive.borrow_mut().take();
    closed
}

/// `ze_zip_object`: a `ZipArchive`'s state.
#[derive(Default)]
pub(crate) struct ZipObject {
    archive: RefCell<Option<Rc<Archive>>>,
    filename: RefCell<Option<Vec<u8>>>,
    last_id: Cell<i64>,
    /// The archive's error, saved by `close()` for the properties.
    err_zip: Cell<c_int>,
    err_sys: Cell<c_int>,
}

impl ZipObject {
    fn new() -> ZipObject {
        ZipObject {
            last_id: Cell::new(-1),
            ..Default::default()
        }
    }

    /// php_zip_object_za
    pub(crate) fn za(&self) -> *mut sys::zip_t {
        self.archive
            .borrow()
            .as_ref()
            .map_or(ptr::null_mut(), |a| a.za.get())
    }

    pub(crate) fn archive(&self) -> Option<Rc<Archive>> {
        self.archive.borrow().clone()
    }

    /// php_zip_status
    fn status(&self) -> i64 {
        let za = self.za();
        if za.is_null() {
            return self.err_zip.get() as i64;
        }
        unsafe {
            let e = sys::zip_get_error(za);
            let c = sys::zip_error_code_zip(e);
            sys::zip_error_fini(e);
            c as i64
        }
    }

    /// php_zip_status_sys
    fn status_sys(&self) -> i64 {
        let za = self.za();
        if za.is_null() {
            return self.err_sys.get() as i64;
        }
        unsafe {
            let e = sys::zip_get_error(za);
            let c = sys::zip_error_code_system(e);
            sys::zip_error_fini(e);
            c as i64
        }
    }

    /// php_zip_get_num_files
    fn num_files(&self) -> i64 {
        let za = self.za();
        if za.is_null() {
            return 0;
        }
        unsafe { sys::zip_get_num_entries(za, 0) }
    }

    /// php_zipobj_get_zip_comment
    fn comment(&self) -> Vec<u8> {
        let za = self.za();
        if za.is_null() {
            return Vec::new();
        }
        let mut len: c_int = 0;
        let p = unsafe { sys::zip_get_archive_comment(za, &mut len, 0) };
        if p.is_null() {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(p.cast::<u8>(), len.max(0) as usize) }.to_vec()
    }
}

/// The state of `this`, a `ZipArchive` (or subclass) object, created on
/// first use (php's `create_object`).
pub(crate) fn zip_object(host: &dyn Host, this: &Value) -> Option<Rc<ZipObject>> {
    if !crate::zend::object_handlers::has_handlers(host, this, &HANDLERS) {
        return None;
    }
    let h = crate::zend::object_handlers::object_of(this)?;
    if let Some(o) = crate::zend::object_handlers::payload_of::<ZipObject>(&h) {
        return Some(o);
    }
    let o = Rc::new(ZipObject::new());
    crate::zend::object_handlers::set_payload(&h, o.clone());
    Some(o)
}

/// The class name php's messages give an object (`object->ce->name`).
fn class_of(host: &dyn Host, this: &Value) -> String {
    host.object_class_name(this)
        .map(|n| String::from_utf8_lossy(&n).into_owned())
        .unwrap_or_else(|| "ZipArchive".into())
}

// --- properties --------------------------------------------------------------

/// php's `zip_prop_handlers`, in registration order.
const PROPS: [&str; 6] = [
    "lastId",
    "status",
    "statusSys",
    "numFiles",
    "filename",
    "comment",
];

/// php_zip_property_reader
fn read_prop(o: &ZipObject, name: &str) -> Value {
    match name {
        "lastId" => Value::Int(o.last_id.get()),
        "status" => Value::Int(o.status()),
        "statusSys" => Value::Int(o.status_sys()),
        "numFiles" => Value::Int(o.num_files()),
        "filename" => Value::str(o.filename.borrow().clone().unwrap_or_default()),
        _ => Value::str(o.comment()),
    }
}

/// `__zip_prop($op, $this, $name)`: php's read_property (0),
/// write_property (1), has_property (2) and unset (3) for the six
/// properties; null for any other name, which the prelude hands to the
/// standard behaviour.
fn fn_zip_prop(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let op = rhp_values::conv::to_int(&deref(&args[0]));
    let this = deref(&args[1]);
    let name = rhp_values::conv::to_string_bytes(&deref(&args[2]));
    // Another name: the prelude's __set creates it, and the engine raises
    // the dynamic-property deprecation by the object's class flags.
    let Some(name) = PROPS.iter().find(|p| p.as_bytes() == name.as_slice()) else {
        return Ok(Value::Null);
    };
    let Some(o) = zip_object(host, &this) else {
        return Ok(Value::Null);
    };
    Ok(match op {
        0 => read_prop(&o, name),
        1 => {
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot write read-only property {}::${name}",
                    class_of(host, &this)
                ),
            ))
        }
        // `isset`: the value is never null.
        _ => Value::Bool(true),
    })
}

/// php_zip_get_properties: the object's own properties with the six
/// read-only ones before them, for every view.
fn get_properties_for(
    host: &mut dyn Host,
    h: &ObjectHandle,
    purpose: PropPurpose,
) -> Result<Option<PhpArray>, Thrown> {
    let o = match crate::zend::object_handlers::payload_of::<ZipObject>(h) {
        Some(o) => o,
        None => {
            let o = Rc::new(ZipObject::new());
            crate::zend::object_handlers::set_payload(h, o.clone());
            o
        }
    };
    let mut a = PhpArray::new();
    for p in PROPS {
        a.insert(ArrayKey::Str(PhpStr::from(p.as_bytes())), read_prop(&o, p));
    }
    // get_object_vars sees the caller's accessible properties, unmangled.
    let own = match purpose {
        PropPurpose::GetObjectVars => match host.object_vars(&Value::Object(h.clone())) {
            Some(Value::Array(v)) => v,
            _ => host.object_props_mangled(h),
        },
        _ => host.object_props_mangled(h),
    };
    for (k, v) in own.iter() {
        a.insert(k.clone(), v.clone());
    }
    Ok(Some(a))
}

// --- callbacks ---------------------------------------------------------------

/// Whether no php code runs any more, as while request shutdown destroys
/// the objects: php reports an exception at once then, and bails out.
fn no_code_running(host: &dyn Host) -> bool {
    host.executing_line() == 0 && host.call_stack().is_empty()
}

/// Run the callback of `a` in `f`. What it throws is kept for the caller of
/// zip_close, and noted when php bails out of it.
fn run_callback<R>(a: &Archive, f: impl FnOnce(&mut dyn Host) -> Result<R, Thrown>) -> Option<R> {
    ffi::call_host(|h| {
        let t = match f(h) {
            Ok(r) => return Ok(Some(r)),
            Err(t) => t,
        };
        if !no_code_running(h) {
            return Err(t);
        }
        // zend_throw_exception_internal with no frame running: a user
        // exception handler takes it, else php reports it and bails out.
        // None is set while the handler runs, nor after it threw.
        let handler = h.set_exception_handler(Value::Null);
        let r = if matches!(handler, Value::Null) {
            Err(t)
        } else {
            h.set_pending_throw(t);
            match h.take_pending_throw() {
                Some(Thrown::Object(o)) => {
                    h.call_callable(&handler, &[Value::Object(o)]).map(|_| None)
                }
                Some(t) => Err(t),
                None => Ok(None),
            }
        };
        if r.is_ok() {
            h.restore_exception_handler();
        }
        a.bailout_callback.set(r.is_err());
        r
    })
    .flatten()
}

/// The bailout leaks `v`: the objects in it are never destructed.
fn leak(host: &mut dyn Host, v: &Value) {
    let mut left = vec![v.clone()];
    while let Some(v) = left.pop() {
        match v {
            Value::Object(o) => host.mark_destructor_called(&o),
            Value::Array(a) => left.extend(a.values().cloned()),
            _ => {}
        }
    }
}

/// php_zip_progress_callback
unsafe extern "C" fn progress_callback(_za: *mut sys::zip_t, state: c_double, ud: *mut c_void) {
    ffi::guard((), || {
        let a = unsafe { &*(ud as *const Archive) };
        // zend_call_known_fcc does nothing while an exception is pending.
        if a.bailout_callback.get() || a.threw.get() || ffi::aborted() {
            return;
        }
        let Some(cb) = a.progress.borrow().clone() else {
            return;
        };
        run_callback(a, |h| h.call_callable(&cb, &[Value::Float(state)]));
    })
}

unsafe extern "C" fn progress_free(ud: *mut c_void) {
    ffi::guard((), || {
        let a = unsafe { &*(ud as *const Archive) };
        let cb = a.progress.borrow_mut().take();
        drop(cb);
    })
}

/// php_zip_cancel_callback
unsafe extern "C" fn cancel_callback(_za: *mut sys::zip_t, ud: *mut c_void) -> c_int {
    ffi::guard(-1, || {
        let a = unsafe { &*(ud as *const Archive) };
        // Freeing the object (no host) closes the archive without PHP.
        if !ffi::has_host() || a.bailout_callback.get() {
            return 0;
        }
        if a.threw.get() || ffi::aborted() {
            return -1;
        }
        let Some(cb) = a.cancel.borrow().clone() else {
            return 0;
        };
        let mut ret = Value::Null;
        let n = run_callback(a, |h| {
            ret = deref(&h.call_callable(&cb, &[])?);
            let previous = match crate::zend::zpp::try_get_long(h, &ret) {
                Ok(Some(n)) => return Ok(n as c_int),
                Ok(None) => None,
                // The conversion's diagnostic was thrown: that fails it too
                // (unless php bails out at the throw).
                Err(t) if t.is_catchable() && !no_code_running(h) => Some(t),
                Err(t) => return Err(t),
            };
            let e = Thrown::type_error(format!(
                "Return value of callback provided to ZipArchive::registerCancelCallback() \
                 must be of type int, {} returned",
                crate::zend::zpp::zval_value_name(h, &ret)
            ));
            Err(match previous {
                Some(p) => h.chain_thrown(e, p),
                None => e,
            })
        });
        if a.bailout_callback.get() {
            ffi::call_host(|h| {
                leak(h, &ret);
                Ok(())
            });
        }
        n.unwrap_or(-1)
    })
}

unsafe extern "C" fn cancel_free(ud: *mut c_void) {
    ffi::guard((), || {
        let a = unsafe { &*(ud as *const Archive) };
        let cb = a.cancel.borrow_mut().take();
        drop(cb);
    })
}

// --- constants and the prelude -----------------------------------------------

/// One of ZipArchive's constants, with its PHP attribute ("" for none).
struct Const {
    name: String,
    value: CVal,
    attr: String,
}

enum CVal {
    Int(i64),
    Str(Vec<u8>),
}

unsafe extern "C" fn collect_constant(
    ctx: *mut c_void,
    name: *const c_char,
    ival: c_longlong,
    sval: *const c_char,
    attr: *const c_char,
) {
    ffi::guard((), || {
        let out = unsafe { &mut *(ctx as *mut Vec<Const>) };
        let s = |p| String::from_utf8_lossy(unsafe { sys::cstr(p) }).into_owned();
        out.push(Const {
            name: s(name),
            value: if sval.is_null() {
                CVal::Int(ival)
            } else {
                CVal::Str(unsafe { sys::cstr(sval) }.to_vec())
            },
            attr: s(attr),
        });
    })
}

/// ZipArchive's constants as the linked zip.h defines them (consts.h).
fn constants() -> &'static [Const] {
    static CONSTS: OnceLock<Vec<Const>> = OnceLock::new();
    CONSTS.get_or_init(|| {
        let mut out: Vec<Const> = Vec::new();
        unsafe {
            sys::rhp_zip_constants(collect_constant, (&mut out as *mut Vec<Const>).cast());
        }
        out
    })
}

/// A PHP literal for a constant's value.
fn php_literal(v: &CVal) -> String {
    match v {
        CVal::Int(n) => n.to_string(),
        CVal::Str(s) => {
            let mut out = String::from("'");
            for &b in s {
                match b {
                    b'\'' => out.push_str("\\'"),
                    b'\\' => out.push_str("\\\\"),
                    _ => out.push(b as char),
                }
            }
            out.push('\'');
            out
        }
    }
}

/// The `ZipArchive` class: its constants from the linked libzip, then the
/// methods (prelude.php).
pub fn prelude() -> &'static str {
    static PRELUDE: OnceLock<String> = OnceLock::new();
    PRELUDE.get_or_init(|| {
        let mut consts = String::new();
        for c in constants() {
            if !c.attr.is_empty() {
                consts.push_str("    ");
                consts.push_str(&c.attr);
                consts.push('\n');
            }
            consts.push_str(&format!(
                "    public const {} = {};\n",
                c.name,
                php_literal(&c.value)
            ));
        }
        include_str!("prelude.php").replace("    // %CONSTANTS%\n", &consts)
    })
}

/// The E_DEPRECATED a fetch of a `#[\Deprecated]` ZipArchive constant
/// raises (FL_RECOMPRESS, from the stub's attribute).
pub(crate) fn class_constant_deprecation(class: &[u8], name: &[u8]) -> Option<String> {
    if !class.eq_ignore_ascii_case(b"ZipArchive") {
        return None;
    }
    let c = constants().iter().find(|c| c.name.as_bytes() == name)?;
    let args = c.attr.strip_prefix("#[\\Deprecated(")?.strip_suffix(")]")?;
    let arg = |key: &str| {
        let rest = &args[args.find(&format!("{key}: '"))? + key.len() + 3..];
        Some(rest[..rest.find('\'')?].to_string())
    };
    let mut msg = format!("Constant ZipArchive::{} is deprecated", c.name);
    if let Some(since) = arg("since") {
        msg.push_str(&format!(" since {since}"));
    }
    if let Some(m) = arg("message") {
        msg.push_str(&format!(", {m}"));
    }
    Some(msg)
}

/// The value of ZipArchive constant `name` in the linked libzip.
pub(crate) fn constant(name: &str) -> Option<i64> {
    constants()
        .iter()
        .find(|c| c.name == name)
        .and_then(|c| match c.value {
            CVal::Int(n) => Some(n),
            CVal::Str(_) => None,
        })
}

/// `ZipArchive::LIBZIP_VERSION`: `zip_libzip_version()`, as php reads it.
pub fn libzip_version() -> String {
    String::from_utf8_lossy(unsafe { sys::cstr(sys::zip_libzip_version()) }).into_owned()
}

/// PHP_MINFO_FUNCTION(zip): the rows of phpinfo's zip table.
pub fn info_rows() -> Vec<(String, String)> {
    let supported = |m: Option<i64>, enc: bool| {
        let yes = match m {
            Some(m) if enc => unsafe { sys::zip_encryption_method_supported(m as u16, 1) != 0 },
            Some(m) => unsafe { sys::zip_compression_method_supported(m as i32, 1) != 0 },
            None => false,
        };
        if yes { "Yes" } else { "No" }.to_string()
    };
    let mut rows = vec![("Zip".into(), "enabled".into())];
    let header = env!("RHP_LIBZIP_VERSION");
    let runtime = libzip_version();
    if header != runtime {
        rows.push(("Libzip headers version".into(), header.into()));
        rows.push(("Libzip library version".into(), runtime));
    } else {
        rows.push(("Libzip version".into(), header.into()));
    }
    rows.push((
        "BZIP2 compression".into(),
        supported(constant("CM_BZIP2"), false),
    ));
    rows.push(("XZ compression".into(), supported(constant("CM_XZ"), false)));
    rows.push((
        "ZSTD compression".into(),
        supported(constant("CM_ZSTD"), false),
    ));
    rows.push((
        "AES-128 encryption".into(),
        supported(constant("EM_AES_128"), true),
    ));
    rows.push((
        "AES-192 encryption".into(),
        supported(constant("EM_AES_192"), true),
    ));
    rows.push((
        "AES-256 encryption".into(),
        supported(constant("EM_AES_256"), true),
    ));
    rows
}

// --- shared helpers ----------------------------------------------------------

pub(crate) use rhp_values::ops::deref;

/// A string argument as C sees php's `char *`: up to the first NUL.
pub(crate) fn c_string(b: &[u8]) -> CString {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    CString::new(&b[..end]).expect("no NUL")
}

/// zpp's `P`/`p`: a path must not contain NUL bytes.
pub(crate) fn check_path(fname: &str, n: usize, pname: &str, b: &[u8]) -> Result<(), Thrown> {
    if b.contains(&0) {
        return Err(crate::zend::zpp::value_error(
            fname,
            n,
            pname,
            "must not contain any null bytes",
        ));
    }
    Ok(())
}

/// zend_argument_must_not_be_empty_error
pub(crate) fn must_not_be_empty(fname: &str, n: usize, pname: &str) -> Thrown {
    crate::zend::zpp::value_error(fname, n, pname, "must not be empty")
}

/// MAXPATHLEN
pub(crate) const MAXPATHLEN: usize = libc::PATH_MAX as usize;

/// php's `expand_filepath`: the absolute path libzip is handed (libzip
/// opens files itself, against the process's directory). `None` for an
/// empty or too long path.
pub(crate) fn expand_filepath(path: &[u8]) -> Option<Vec<u8>> {
    if path.is_empty() {
        return None;
    }
    let p = crate::zend::virtual_cwd::expand_filepath(path);
    (p.len() < MAXPATHLEN - 1).then_some(p)
}

/// `zip_stat_t` as php's RETURN_SB array.
pub(crate) fn stat_array(sb: &sys::zip_stat_t) -> Value {
    let mut a = PhpArray::new();
    let mut put = |k: &str, v: Value| a.insert(ArrayKey::from_bytes(k.as_bytes()), v);
    put("name", Value::str(unsafe { sys::cstr(sb.name) }));
    put("index", Value::Int(sb.index as i64));
    put("crc", Value::Int(sb.crc as i64));
    put("size", Value::Int(sb.size as i64));
    put("mtime", Value::Int(sb.mtime));
    put("comp_size", Value::Int(sb.comp_size as i64));
    put("comp_method", Value::Int(sb.comp_method as i64));
    put("encryption_method", Value::Int(sb.encryption_method as i64));
    Value::Array(a)
}

/// php_zip_file_error: an entry's error code and message.
pub(crate) fn file_error(zf: *mut sys::zip_file_t) -> (c_int, String) {
    unsafe {
        let e = sys::zip_file_get_error(zf);
        let msg = String::from_utf8_lossy(sys::cstr(sys::zip_error_strerror(e))).into_owned();
        (sys::zip_error_code_zip(e), msg)
    }
}

// --- registration ------------------------------------------------------------

pub fn register(m: &mut crate::Registry) {
    procedural::register(m);
    crate::register_helpers(
        m,
        &[
            ("__zip", archive::fn_zip, 2, None),
            ("__zip_prop", fn_zip_prop, 3, None),
        ],
    );
}
