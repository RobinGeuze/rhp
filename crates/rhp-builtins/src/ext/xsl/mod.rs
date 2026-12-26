//! The `xsl` extension on libxslt and libexslt, ported from php-src ext/xsl
//! (php_xsl.c here, xsltprocessor.c in [`xsltprocessor`]; BSD-3-Clause).
//! libxslt works on the libxml2 trees ext/dom and ext/simplexml own, so rhp
//! links the libxslt built for the libxml2 it links
//! (docs/design/libraries.md).
//!
//! `XSLTProcessor` is PHP source (`PRELUDE_PHP`): its methods call
//! `__xsl("XSLTProcessor::method", $this, ...)`. A processor's native state
//! is its payload, an [`XslObject`]. PHP functions a stylesheet calls go
//! through ext/dom's `xpath_callbacks`.

mod sys;
mod xsltprocessor;

use std::cell::{Cell, RefCell};
use std::ptr;
use std::rc::Rc;
use std::sync::Once;

use rhp_values::{conv, ObjectHandle, Value};

use crate::ext::dom::xpath_callbacks::Callbacks;
use crate::ext::libxml::node::{self as lxn, NodeObject, RefObj};
use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers};
use crate::{Host, Thrown};

const XSL_SECPREF_NONE: i64 = 0;
const XSL_SECPREF_READ_FILE: i64 = 2;
const XSL_SECPREF_WRITE_FILE: i64 = 4;
const XSL_SECPREF_CREATE_DIRECTORY: i64 = 8;
const XSL_SECPREF_READ_NETWORK: i64 = 16;
const XSL_SECPREF_WRITE_NETWORK: i64 = 32;
/// Default == disable all write access
const XSL_SECPREF_DEFAULT: i64 =
    XSL_SECPREF_WRITE_NETWORK | XSL_SECPREF_CREATE_DIRECTORY | XSL_SECPREF_WRITE_FILE;

/// `xsl_object`
struct XslObject {
    ptr: Cell<*mut sys::xsltStylesheet>,
    parameter: RefCell<Vec<(Vec<u8>, Vec<u8>)>>,
    transform_depth: Cell<u32>,
    has_keys: Cell<bool>,
    sheet_ref_obj: Cell<*mut RefObj>,
    security_prefs: Cell<i64>,
    xpath_callbacks: Callbacks,
    /// The document reference of the running transformation's source.
    doc: RefCell<Option<Rc<NodeObject>>>,
    profiling: RefCell<Option<Vec<u8>>>,
}

impl XslObject {
    /// xsl_objects_new
    fn new() -> XslObject {
        minit();
        XslObject {
            ptr: Cell::new(ptr::null_mut()),
            parameter: RefCell::default(),
            transform_depth: Cell::new(0),
            has_keys: Cell::new(false),
            sheet_ref_obj: Cell::new(ptr::null_mut()),
            security_prefs: Cell::new(XSL_SECPREF_DEFAULT),
            xpath_callbacks: Callbacks::default(),
            doc: RefCell::default(),
            profiling: RefCell::default(),
        }
    }

    /// xsl_free_sheet
    fn free_sheet(&self) {
        let sheet = self.ptr.replace(ptr::null_mut());
        if !sheet.is_null() {
            unsafe { sys::xsltFreeStylesheet(sheet) };
        }
    }
}

impl Drop for XslObject {
    /// xsl_objects_free_storage
    fn drop(&mut self) {
        self.xpath_callbacks.clear();
        self.free_sheet();
        if let Some(doc) = self.doc.take() {
            lxn::decrement_doc_ref(&doc);
        }
        let r = self.sheet_ref_obj.replace(ptr::null_mut());
        if !r.is_null() {
            unsafe { lxn::decrement_doc_ref_directly(r) };
        }
    }
}

/// PHP_MINIT_FUNCTION(xsl)'s libxslt part: process-wide, on first use.
fn minit() {
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        sys::rhp_xsl_minit(
            xsltprocessor::ext_function_string_php,
            xsltprocessor::ext_function_object_php,
        )
    });
}

/// `Z_XSL_P`: the payload of `this`, made on first use.
fn intern(this: &Value) -> Rc<XslObject> {
    if let Some(x) = object_handlers::payload::<XslObject>(this) {
        return x;
    }
    let h = object_handlers::object_of(this).expect("an XSLTProcessor");
    let x = Rc::new(XslObject::new());
    object_handlers::set_payload(&h, x.clone());
    x
}

/// xsl_objects_get_gc
fn get_gc(h: &ObjectHandle, out: &mut Vec<Value>) {
    if let Some(x) = object_handlers::payload_of::<XslObject>(h) {
        x.xpath_callbacks.get_gc(out);
    }
}

/// xsl_is_validated_property
fn is_validated_property(name: &[u8]) -> bool {
    name == b"maxTemplateDepth" || name == b"maxTemplateVars"
}

/// `__xsl_write_property($this, $name, $value)`: the value to store
/// (xsl_objects_write_property_with_validation).
fn fn_write_property(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let arg = |i: usize| {
        args.get(i)
            .map(rhp_values::ops::deref)
            .unwrap_or(Value::Null)
    };
    let (this, name, v) = (arg(0), conv::to_str(&arg(1)), arg(2));
    let name = String::from_utf8_lossy(&name).into_owned();
    let strict = host.arg_uses_strict_types();
    let n = match &v {
        Value::Int(n) => *n,
        _ => {
            let n = match &v {
                Value::Null => None,
                _ if strict => None,
                _ => match crate::zend::zpp::long_value(host, &v, 1, "", "", "int") {
                    Ok(n) => Some(n),
                    // (An exception of a deprecation's handler.)
                    Err(t @ Thrown::Object(_)) => return Err(t),
                    Err(_) => None,
                },
            };
            n.ok_or_else(|| {
                Thrown::type_error(format!(
                    "Cannot assign {} to property XSLTProcessor::${name} of type int",
                    crate::zend::zpp::zval_value_name(host, &v)
                ))
            })?
        }
    };
    if n < 0 {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "{}::${name} must be greater than or equal to 0",
                rhp_values::text::lossless(&host.object_class_name(&this).unwrap_or_default())
            ),
        ));
    }
    Ok(Value::Int(n))
}

fn refuse(
    host: &mut dyn Host,
    h: &ObjectHandle,
    name: &[u8],
    message: impl FnOnce(String) -> String,
) -> Result<(), Thrown> {
    if !is_validated_property(name) {
        return Ok(());
    }
    let class = host.object_class_name(&Value::Object(h.clone()));
    let prop = format!(
        "{}::${}",
        rhp_values::text::lossless(&class.unwrap_or_default()),
        rhp_values::text::lossless(name)
    );
    Err(Thrown::error("Error", message(prop)))
}

/// xsl_objects_get_property_ptr_ptr and xsl_objects_read_property
fn write_fetch(host: &mut dyn Host, h: &ObjectHandle, name: &[u8]) -> Result<(), Thrown> {
    refuse(host, h, name, |p| {
        format!("Indirect modification of {p} is not allowed")
    })
}

/// xsl_objects_unset_property
fn unset_property(host: &mut dyn Host, h: &ObjectHandle, name: &[u8]) -> Result<(), Thrown> {
    refuse(host, h, name, |p| format!("Cannot unset {p}"))
}

static XSL_HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::None,
    get_gc: Some(get_gc),
    write_fetch: Some(write_fetch),
    unset_property: Some(unset_property),
    ..ObjectHandlers::STD
};

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "XSLTProcessor",
    handlers: &XSL_HANDLERS,
    create_object: true,
}];

pub const PRELUDE_PHP: &str = include_str!("prelude.php");

pub fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__xsl", xsltprocessor::fn_xsl, 2, None),
            ("__xsl_write_property", fn_write_property, 3, Some(3)),
        ],
    );
}

pub fn constants() -> Vec<(&'static str, Value)> {
    let i = Value::Int;
    let version = |v: &str| Value::Int(v.parse().expect("a numeric version macro"));
    vec![
        ("XSL_CLONE_AUTO", i(0)),
        ("XSL_CLONE_NEVER", i(-1)),
        ("XSL_CLONE_ALWAYS", i(1)),
        ("XSL_SECPREF_NONE", i(XSL_SECPREF_NONE)),
        ("XSL_SECPREF_READ_FILE", i(XSL_SECPREF_READ_FILE)),
        ("XSL_SECPREF_WRITE_FILE", i(XSL_SECPREF_WRITE_FILE)),
        (
            "XSL_SECPREF_CREATE_DIRECTORY",
            i(XSL_SECPREF_CREATE_DIRECTORY),
        ),
        ("XSL_SECPREF_READ_NETWORK", i(XSL_SECPREF_READ_NETWORK)),
        ("XSL_SECPREF_WRITE_NETWORK", i(XSL_SECPREF_WRITE_NETWORK)),
        ("XSL_SECPREF_DEFAULT", i(XSL_SECPREF_DEFAULT)),
        ("LIBXSLT_VERSION", version(env!("RHP_LIBXSLT_VERSION"))),
        (
            "LIBXSLT_DOTTED_VERSION",
            Value::str(env!("RHP_LIBXSLT_DOTTED_VERSION")),
        ),
        ("LIBEXSLT_VERSION", version(env!("RHP_LIBEXSLT_VERSION"))),
        (
            "LIBEXSLT_DOTTED_VERSION",
            Value::str(env!("RHP_LIBEXSLT_DOTTED_VERSION")),
        ),
    ]
}

/// PHP_MINFO_FUNCTION(xsl)
pub(crate) fn info() -> Vec<(&'static str, String)> {
    let dotted = |v: i32| format!("{}.{}.{}", v / 10000, v % 10000 / 100, v % 100);
    vec![
        ("XSL", "enabled".into()),
        (
            "libxslt Version",
            dotted(unsafe { sys::rhp_xsl_libxslt_version() }),
        ),
        (
            "libxslt compiled against libxml Version",
            dotted(unsafe { sys::rhp_xsl_libxml_version() }),
        ),
        ("EXSLT", "enabled".into()),
        (
            "libexslt Version",
            env!("RHP_LIBEXSLT_DOTTED_VERSION").into(),
        ),
    ]
}
