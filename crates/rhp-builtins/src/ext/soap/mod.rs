//! The `soap` extension, ported from php-src ext/soap (BSD-3-Clause):
//! php_encoding.c is [`encoding`], php_xml.c [`xml`], php_schema.c
//! [`schema`], php_sdl.c [`sdl`] and [`sdl_cache`], php_http.c [`http`],
//! php_packet_soap.c [`packet_soap`]; of soap.c the messages are in
//! [`serialize`], `SoapClient` in [`client`], `SoapServer` in [`server`] and
//! the rest here.
//!
//! The classes are PHP source (`PRELUDE_PHP`): their methods call
//! `__soap("Class::method", $this, ...)`.
//!
//! php reports what is wrong with a message or a WSDL document as a fatal
//! error, which its error callback turns into an exception (a client) or
//! into the response (a server). Here [`soap_error`] makes the exception
//! ([`Thrown`] goes up as php's bailout does), and the VM's error display
//! asks [`error_cb`] about the others.

mod client;
mod encoding;
mod http;
mod packet_soap;
mod schema;
mod sdl;
mod sdl_cache;
mod serialize;
mod server;
mod sys;
mod types;
mod xml;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::{conv, ObjectHandle, PhpArray, PhpStr, Value};

use crate::ext::libxml::sys::xmlCharEncodingHandler;
use crate::ext::uri::PhpUri;
use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers};
use crate::{Host, Thrown};
use encoding::{c_cut, get_conversion, is_class, R};
use types::{Encode, EncodePtr, Mapping, Sdl, SdlPtr, Table, ToXml, ToZval};

pub(crate) const SOAP_1_1: i32 = 1;
pub(crate) const SOAP_1_2: i32 = 2;

const SOAP_ACTOR_NEXT: i64 = 1;
const SOAP_ACTOR_NONE: i64 = 2;
const SOAP_ACTOR_UNLIMATERECEIVER: i64 = 3;

const SOAP_COMPRESSION_ACCEPT: i64 = 0x20;
const SOAP_COMPRESSION_GZIP: i64 = 0x00;
const SOAP_COMPRESSION_DEFLATE: i64 = 0x10;

const SOAP_AUTHENTICATION_BASIC: i64 = 0;
const SOAP_AUTHENTICATION_DIGEST: i64 = 1;

pub(crate) const SOAP_SINGLE_ELEMENT_ARRAYS: i64 = 1;
const SOAP_WAIT_ONE_WAY_CALLS: i64 = 2;
pub(crate) const SOAP_USE_XSI_ARRAY_TYPE: i64 = 4;

const WSDL_CACHE_NONE: i64 = 0;
const WSDL_CACHE_DISK: i64 = 1;
const WSDL_CACHE_MEMORY: i64 = 2;
const WSDL_CACHE_BOTH: i64 = 3;

const SOAP_SSL_METHOD_TLS: i64 = 0;
const SOAP_SSL_METHOD_SSLV2: i64 = 1;
const SOAP_SSL_METHOD_SSLV3: i64 = 2;
const SOAP_SSL_METHOD_SSLV23: i64 = 3;

pub(crate) const SOAP_MAX_XML_DEPTH: u32 = 2048;
pub(crate) const SOAP_MAX_DECODE_DEPTH: i32 = 2048 * 2;

const WSDL_HEADER_KEEP_AUTHORIZATION: i64 = 1;
const WSDL_HEADER_KEEP_PROXY_AUTHORIZATION: i64 = 2;
const WSDL_HEADER_KEEP_COOKIES: i64 = 4;

const SOAP_1_1_ACTOR_NEXT: &str = "http://schemas.xmlsoap.org/soap/actor/next";
const SOAP_1_2_ACTOR_NEXT: &str = "http://www.w3.org/2003/05/soap-envelope/role/next";
const SOAP_1_2_ACTOR_NONE: &str = "http://www.w3.org/2003/05/soap-envelope/role/none";
const SOAP_1_2_ACTOR_UNLIMATERECEIVER: &str =
    "http://www.w3.org/2003/05/soap-envelope/role/ultimateReceiver";

pub(crate) const XSD_NAMESPACE: &str = "http://www.w3.org/2001/XMLSchema";
pub(crate) const XSD_1999_NAMESPACE: &str = "http://www.w3.org/1999/XMLSchema";
pub(crate) const XSD_DRAFT_2000_NAMESPACE: &str = "http://www.w3.org/2000/10/XMLSchema";
pub(crate) const XSI_NAMESPACE: &str = "http://www.w3.org/2001/XMLSchema-instance";
pub(crate) const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";
const SOAP_1_1_ENV_NAMESPACE: &str = "http://schemas.xmlsoap.org/soap/envelope/";
pub(crate) const SOAP_1_1_ENC_NAMESPACE: &str = "http://schemas.xmlsoap.org/soap/encoding/";
const SOAP_1_2_ENV_NAMESPACE: &str = "http://www.w3.org/2003/05/soap-envelope";
pub(crate) const SOAP_1_2_ENC_NAMESPACE: &str = "http://www.w3.org/2003/05/soap-encoding";
pub(crate) const APACHE_NAMESPACE: &str = "http://xml.apache.org/xml-soap";
const WSDL_NAMESPACE: &str = "http://schemas.xmlsoap.org/wsdl/";
const WSDL_SOAP11_NAMESPACE: &str = "http://schemas.xmlsoap.org/wsdl/soap/";
const WSDL_SOAP12_NAMESPACE: &str = "http://schemas.xmlsoap.org/wsdl/soap12/";
const RPC_SOAP12_NAMESPACE: &str = "http://www.w3.org/2003/05/soap-rpc";
const WSDL_HTTP11_NAMESPACE: &str = "http://schemas.xmlsoap.org/wsdl/http/";
const WSDL_HTTP12_NAMESPACE: &str = "http://www.w3.org/2003/05/soap/bindings/HTTP/";
const WSDL_HTTP_TRANSPORT: &str = "http://schemas.xmlsoap.org/soap/http";

pub(crate) const UNKNOWN_TYPE: i32 = 999998;
pub(crate) const END_KNOWN_TYPES: i32 = 999999;
pub(crate) const APACHE_MAP: i32 = 200;
pub(crate) const SOAP_ENC_ARRAY: i32 = 300;
pub(crate) const SOAP_ENC_OBJECT: i32 = 301;
pub(crate) const XSD_1999_TIMEINSTANT: i32 = 401;

macro_rules! xsd_types {
    ($($name:ident = $n:expr),* $(,)?) => {
        $(pub(crate) const $name: i32 = $n;)*
        /// The ones a script sees.
        const XSD_TYPES: &[(&str, i32)] = &[$((stringify!($name), $n)),*];
    };
}

xsd_types! {
    XSD_STRING = 101,
    XSD_BOOLEAN = 102,
    XSD_DECIMAL = 103,
    XSD_FLOAT = 104,
    XSD_DOUBLE = 105,
    XSD_DURATION = 106,
    XSD_DATETIME = 107,
    XSD_TIME = 108,
    XSD_DATE = 109,
    XSD_GYEARMONTH = 110,
    XSD_GYEAR = 111,
    XSD_GMONTHDAY = 112,
    XSD_GDAY = 113,
    XSD_GMONTH = 114,
    XSD_HEXBINARY = 115,
    XSD_BASE64BINARY = 116,
    XSD_ANYURI = 117,
    XSD_QNAME = 118,
    XSD_NOTATION = 119,
    XSD_NORMALIZEDSTRING = 120,
    XSD_TOKEN = 121,
    XSD_LANGUAGE = 122,
    XSD_NMTOKEN = 123,
    XSD_NAME = 124,
    XSD_NCNAME = 125,
    XSD_ID = 126,
    XSD_IDREF = 127,
    XSD_IDREFS = 128,
    XSD_ENTITY = 129,
    XSD_ENTITIES = 130,
    XSD_INTEGER = 131,
    XSD_NONPOSITIVEINTEGER = 132,
    XSD_NEGATIVEINTEGER = 133,
    XSD_LONG = 134,
    XSD_INT = 135,
    XSD_SHORT = 136,
    XSD_BYTE = 137,
    XSD_NONNEGATIVEINTEGER = 138,
    XSD_UNSIGNEDLONG = 139,
    XSD_UNSIGNEDINT = 140,
    XSD_UNSIGNEDSHORT = 141,
    XSD_UNSIGNEDBYTE = 142,
    XSD_POSITIVEINTEGER = 143,
    XSD_NMTOKENS = 144,
    XSD_ANYTYPE = 145,
    XSD_ANYXML = 147,
}
pub(crate) const XSD_UR_TYPE: i32 = 146;

pub fn constants() -> Vec<(&'static str, Value)> {
    let mut all: Vec<(&'static str, Value)> = [
        ("SOAP_1_1", SOAP_1_1 as i64),
        ("SOAP_1_2", SOAP_1_2 as i64),
        ("SOAP_PERSISTENCE_SESSION", server::SOAP_PERSISTENCE_SESSION),
        ("SOAP_PERSISTENCE_REQUEST", server::SOAP_PERSISTENCE_REQUEST),
        ("SOAP_FUNCTIONS_ALL", server::SOAP_FUNCTIONS_ALL),
        ("SOAP_ENCODED", types::SOAP_ENCODED as i64),
        ("SOAP_LITERAL", types::SOAP_LITERAL as i64),
        ("SOAP_RPC", types::SOAP_RPC as i64),
        ("SOAP_DOCUMENT", types::SOAP_DOCUMENT as i64),
        ("SOAP_ACTOR_NEXT", SOAP_ACTOR_NEXT),
        ("SOAP_ACTOR_NONE", SOAP_ACTOR_NONE),
        ("SOAP_ACTOR_UNLIMATERECEIVER", SOAP_ACTOR_UNLIMATERECEIVER),
        ("SOAP_COMPRESSION_ACCEPT", SOAP_COMPRESSION_ACCEPT),
        ("SOAP_COMPRESSION_GZIP", SOAP_COMPRESSION_GZIP),
        ("SOAP_COMPRESSION_DEFLATE", SOAP_COMPRESSION_DEFLATE),
        ("SOAP_AUTHENTICATION_BASIC", SOAP_AUTHENTICATION_BASIC),
        ("SOAP_AUTHENTICATION_DIGEST", SOAP_AUTHENTICATION_DIGEST),
        ("UNKNOWN_TYPE", UNKNOWN_TYPE as i64),
        ("XSD_1999_TIMEINSTANT", XSD_1999_TIMEINSTANT as i64),
        ("APACHE_MAP", APACHE_MAP as i64),
        ("SOAP_ENC_OBJECT", SOAP_ENC_OBJECT as i64),
        ("SOAP_ENC_ARRAY", SOAP_ENC_ARRAY as i64),
        ("SOAP_SINGLE_ELEMENT_ARRAYS", SOAP_SINGLE_ELEMENT_ARRAYS),
        ("SOAP_WAIT_ONE_WAY_CALLS", SOAP_WAIT_ONE_WAY_CALLS),
        ("SOAP_USE_XSI_ARRAY_TYPE", SOAP_USE_XSI_ARRAY_TYPE),
        ("WSDL_CACHE_NONE", WSDL_CACHE_NONE),
        ("WSDL_CACHE_DISK", WSDL_CACHE_DISK),
        ("WSDL_CACHE_MEMORY", WSDL_CACHE_MEMORY),
        ("WSDL_CACHE_BOTH", WSDL_CACHE_BOTH),
        ("SOAP_SSL_METHOD_TLS", SOAP_SSL_METHOD_TLS),
        ("SOAP_SSL_METHOD_SSLv2", SOAP_SSL_METHOD_SSLV2),
        ("SOAP_SSL_METHOD_SSLv3", SOAP_SSL_METHOD_SSLV3),
        ("SOAP_SSL_METHOD_SSLv23", SOAP_SSL_METHOD_SSLV23),
    ]
    .into_iter()
    .map(|(k, v)| (k, Value::Int(v)))
    .collect();
    all.extend(XSD_TYPES.iter().map(|(k, v)| (*k, Value::Int(*v as i64))));
    all.push(("XSD_NAMESPACE", Value::str(XSD_NAMESPACE)));
    all.push(("XSD_1999_NAMESPACE", Value::str(XSD_1999_NAMESPACE)));
    all
}

type Typemap = Rc<Table<EncodePtr>>;

/// php's module globals; the ini settings are read where they are used and
/// the cache of documents is `sdl_cache`'s.
pub(crate) struct Globals {
    pub(crate) typemap: RefCell<Option<Typemap>>,
    pub(crate) cur_uniq_ns: Cell<i32>,
    pub(crate) cur_uniq_ref: Cell<i32>,
    pub(crate) decode_depth: Cell<i32>,
    soap_version: Cell<i32>,
    sdl: RefCell<Option<SdlPtr>>,
    error_code: Cell<Option<&'static str>>,
    error_object: RefCell<Option<ObjectHandle>>,
    use_soap_error_handler: Cell<bool>,
    pub(crate) encoding: Cell<*mut xmlCharEncodingHandler>,
    class_map: RefCell<Option<PhpArray>>,
    features: Cell<i64>,
    /// The method at work, not one of php's globals.
    method: RefCell<Option<String>>,
    /// The fault a fatal error became ([`throw_fatal`]), until the client's
    /// method ends; not one of php's globals either.
    thrown: RefCell<Option<Value>>,
}

thread_local! {
    static GLOBALS: Globals = const {
        Globals {
            typemap: RefCell::new(None),
            cur_uniq_ns: Cell::new(0),
            cur_uniq_ref: Cell::new(0),
            decode_depth: Cell::new(0),
            soap_version: Cell::new(SOAP_1_1),
            sdl: RefCell::new(None),
            error_code: Cell::new(None),
            error_object: RefCell::new(None),
            use_soap_error_handler: Cell::new(false),
            encoding: Cell::new(std::ptr::null_mut()),
            class_map: RefCell::new(None),
            features: Cell::new(0),
            method: RefCell::new(None),
            thrown: RefCell::new(None),
        }
    };
}

pub(crate) fn with<T>(f: impl FnOnce(&Globals) -> T) -> T {
    GLOBALS.with(f)
}

/// PHP_RINIT
pub(crate) fn reset_state() {
    let old = with(|g| {
        g.error_code.set(None);
        g.use_soap_error_handler.set(false);
        g.soap_version.set(SOAP_1_1);
        g.encoding.set(std::ptr::null_mut());
        g.features.set(0);
        (
            g.typemap.take(),
            g.sdl.take(),
            g.error_object.take(),
            g.class_map.take(),
            g.method.take(),
            g.thrown.take(),
        )
    });
    drop(old);
    encoding::encode_finish();
}

pub(crate) fn sdl() -> Option<SdlPtr> {
    with(|g| g.sdl.borrow().clone())
}

pub(crate) fn soap_version() -> i32 {
    with(|g| g.soap_version.get())
}

pub(crate) fn features() -> i64 {
    with(|g| g.features.get())
}

pub(crate) fn class_map() -> Option<PhpArray> {
    with(|g| g.class_map.borrow().clone())
}

pub(crate) fn typemap_find(key: &[u8]) -> Option<EncodePtr> {
    with(|g| g.typemap.borrow().as_ref()?.find(key))
}

/// What a message is written and read with.
struct Settings {
    sdl: Option<SdlPtr>,
    encoding: *mut xmlCharEncodingHandler,
    class_map: Option<PhpArray>,
    typemap: Option<Typemap>,
    features: i64,
}

impl Settings {
    /// Make these the current ones; the result puts the old ones back.
    fn set(self) -> Settings {
        with(|g| Settings {
            sdl: g.sdl.replace(self.sdl),
            encoding: g.encoding.replace(self.encoding),
            class_map: g.class_map.replace(self.class_map),
            typemap: g.typemap.replace(self.typemap),
            features: g.features.replace(self.features),
        })
    }
}

/// SOAP_CLIENT_BEGIN_CODE, SOAP_SERVER_BEGIN_CODE
struct Code {
    handler: bool,
    error_code: Option<&'static str>,
    error_object: Option<ObjectHandle>,
    soap_version: i32,
}

impl Code {
    fn begin(this: &ObjectHandle, code: &'static str) -> Code {
        with(|g| Code {
            handler: g.use_soap_error_handler.replace(true),
            error_code: g.error_code.replace(Some(code)),
            error_object: g.error_object.replace(Some(this.clone())),
            soap_version: g.soap_version.get(),
        })
    }

    /// SOAP_CLIENT_END_CODE, SOAP_SERVER_END_CODE
    fn end(self) {
        let old = with(|g| {
            g.use_soap_error_handler.set(self.handler);
            g.error_code.set(self.error_code);
            g.soap_version.set(self.soap_version);
            g.error_object.replace(self.error_object)
        });
        drop(old);
    }

    /// [`Code::end`] of a client's method: a bailout that [`throw_fatal`]
    /// began ends here.
    fn end_client<T>(self, r: R<T>) -> R<T> {
        self.end();
        match (r, with(|g| g.thrown.take())) {
            (Err(Thrown::Exit(_)), Some(Value::Object(fault))) => Err(Thrown::Object(fault)),
            (r, _) => r,
        }
    }
}

fn ini_long(host: &dyn Host, name: &[u8]) -> i64 {
    conv::to_int(&Value::str(host.ini_get(name).unwrap_or_default()))
}

/// The `cache_wsdl` option's default.
fn cache_mode(host: &dyn Host) -> i64 {
    if ini_long(host, b"soap.wsdl_cache_enabled") != 0 {
        ini_long(host, b"soap.wsdl_cache")
    } else {
        WSDL_CACHE_NONE
    }
}

fn is_a_value(host: &dyn Host, v: &Value, class: &str) -> bool {
    matches!(v, Value::Object(_))
        && host
            .object_class_name(v)
            .is_some_and(|n| host.reflect_is_a(&n, class.as_bytes()))
}

fn is_a(host: &dyn Host, h: &ObjectHandle, class: &str) -> bool {
    is_a_value(host, &Value::Object(h.clone()), class)
}

fn client_prop(h: &ObjectHandle, name: &str) -> Value {
    encoding::raw_prop_deref(h, &format!("\0SoapClient\0{name}"))
}

/// A property of `h`, if it is a client.
fn client_prop_of(host: &dyn Host, h: &ObjectHandle, name: &str) -> Option<Value> {
    is_a(host, h, "SoapClient").then(|| client_prop(h, name))
}

fn set_client_prop(host: &mut dyn Host, h: &ObjectHandle, name: &str, v: Value) {
    let storage = PhpStr::from(format!("\0SoapClient\0{name}").as_str());
    host.prop_store(h, &storage, Some(v));
}

fn set_prop(host: &mut dyn Host, h: &ObjectHandle, name: &str, v: Value) {
    host.prop_store(h, &PhpStr::from(name), Some(v));
}

// ---- errors ----

/// `php_error(E_ERROR, ...)` in this extension's code: a client throws it.
fn error(host: &mut dyn Host, msg: &[u8]) -> Thrown {
    let client = with(|g| {
        g.use_soap_error_handler
            .get()
            .then(|| g.error_object.borrow().clone())
            .flatten()
    });
    if let Some(client) = client {
        if is_a(host, &client, "SoapClient") && throws(&client) {
            // zend_error reports an exception that is pending first.
            match host.take_pending_throw() {
                Some(t) if t.is_catchable() => {
                    if let Some(t) = host.exception_error(t, crate::E_WARNING) {
                        return t;
                    }
                }
                Some(t) => return t,
                None => {}
            }
            let code = with(|g| g.error_code.get()).unwrap_or("Client");
            return match add_soap_fault(host, &client, Some(code), Some(msg)) {
                Ok(Value::Object(h)) => Thrown::Object(h),
                Ok(_) => host.fatal_error(msg),
                Err(t) => t,
            };
        }
    }
    host.fatal_error(msg)
}

/// The `exceptions` option.
fn throws(client: &ObjectHandle) -> bool {
    !matches!(client_prop(client, "_exceptions"), Value::Bool(false))
}

/// soap_error0 .. soap_error3 with E_ERROR
pub(crate) fn soap_error(host: &mut dyn Host, msg: &[u8]) -> Thrown {
    error(host, &[b"SOAP-ERROR: ", msg].concat())
}

/// `php_error_docref(NULL, E_ERROR, ...)`
fn docref_error(host: &mut dyn Host, msg: &[u8]) -> Thrown {
    let msg = [running(host).as_bytes(), b"(): ", msg].concat();
    let msg = host.docref_text(&msg);
    error(host, &msg)
}

/// `php_error_docref(NULL, level, ...)`
fn docref(host: &mut dyn Host, level: i64, msg: &[u8]) -> R<()> {
    let msg = [running(host).as_bytes(), b"(): ", msg].concat();
    let msg = host.docref_text(&msg);
    host.emit_diagnostic(level, &msg)
}

/// The function php's messages name: the method at work, also when another
/// one of this extension called it (`__doRequest()`).
pub(crate) fn running(host: &dyn Host) -> String {
    with(|g| g.method.borrow().clone()).unwrap_or_else(|| host.active_function_name())
}

/// What php's `zend_error_cb` does with an error while a client or a server
/// works (or after `use_soap_error_handler()`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ErrorCb {
    /// Not this extension's.
    Default,
    /// Neither logged nor shown.
    Ignore,
    /// Logged; [`server_fault_of_error`] sends a fatal one.
    Log,
}

const E_FATAL_ERRORS: i64 = 1 | 16 | 64 | 256 | 4 | 4096;

/// soap_error_handler
pub fn error_cb(host: &dyn Host, level: i64) -> ErrorCb {
    if !with(|g| g.use_soap_error_handler.get()) {
        return ErrorCb::Default;
    }
    let object = with(|g| g.error_object.borrow().clone());
    match object {
        Some(client) if is_a(host, &client, "SoapClient") => {
            // Ignore libxml warnings during WSDL parsing
            let wsdl = with(|g| g.error_code.get()) == Some("WSDL");
            if level & E_FATAL_ERRORS == 0 && throws(&client) && wsdl {
                ErrorCb::Ignore
            } else {
                ErrorCb::Default
            }
        }
        _ => ErrorCb::Log,
    }
}

/// soap_real_error_handler for a fatal error under a client that throws: it
/// is no error but a SoapFault, thrown where the client's method ends. The
/// caller bails out then.
pub fn throw_fatal(host: &mut dyn Host, level: i64, message: &[u8]) -> bool {
    if level & E_FATAL_ERRORS == 0 || !with(|g| g.use_soap_error_handler.get()) {
        return false;
    }
    let Some(client) = with(|g| g.error_object.borrow().clone()) else {
        return false;
    };
    if !is_a(host, &client, "SoapClient") || !throws(&client) {
        return false;
    }
    let code = with(|g| g.error_code.get()).unwrap_or("Client");
    match add_soap_fault(host, &client, Some(code), Some(message)) {
        Ok(fault) => {
            drop(with(|g| g.thrown.replace(Some(fault))));
            true
        }
        Err(_) => false,
    }
}

/// The rest of soap_real_error_handler, for a server's fatal error:
/// before it is logged ...
pub fn fault_of_error(host: &mut dyn Host, level: i64, message: &[u8]) -> Option<Value> {
    if level & E_FATAL_ERRORS == 0 {
        return None;
    }
    server::fault_of_error(host, message)
}

/// ... and after.
pub fn send_fault(host: &mut dyn Host, fault: &Value) {
    let _ = server::soap_server_fault_ex(host, None, fault, None);
}

/// set_soap_fault with a new SoapFault
#[allow(clippy::too_many_arguments)]
fn new_soap_fault(
    host: &mut dyn Host,
    code: Option<&[u8]>,
    string: Option<&[u8]>,
    actor: Option<&[u8]>,
    detail: Option<Value>,
    name: Option<&[u8]>,
    lang: &[u8],
) -> R<Value> {
    let fault = host.reflect_new_instance(b"SoapFault", vec![], false)?;
    if let Value::Object(h) = &fault {
        set_soap_fault(host, h, None, code, string, actor, detail, name, lang);
    }
    Ok(fault)
}

#[allow(clippy::too_many_arguments)]
fn set_soap_fault(
    host: &mut dyn Host,
    h: &ObjectHandle,
    code_ns: Option<&[u8]>,
    code: Option<&[u8]>,
    string: Option<&[u8]>,
    actor: Option<&[u8]>,
    detail: Option<Value>,
    name: Option<&[u8]>,
    lang: &[u8],
) {
    let string = Value::str(c_cut(string.unwrap_or(b"")));
    set_prop(host, h, "faultstring", string.clone());
    set_prop(host, h, "message", string);
    if let Some(code) = code {
        let mut code = c_cut(code);
        let ns = match (code_ns, soap_version()) {
            (Some(ns), _) => Some(c_cut(ns)),
            (None, SOAP_1_1) => matches!(
                code,
                b"Client" | b"Server" | b"VersionMismatch" | b"MustUnderstand"
            )
            .then_some(SOAP_1_1_ENV_NAMESPACE.as_bytes()),
            _ => {
                let known = match code {
                    b"Client" => Some(&b"Sender"[..]),
                    b"Server" => Some(&b"Receiver"[..]),
                    b"VersionMismatch" | b"MustUnderstand" | b"DataEncodingUnknown" => Some(code),
                    _ => None,
                };
                code = known.unwrap_or(code);
                known.map(|_| SOAP_1_2_ENV_NAMESPACE.as_bytes())
            }
        };
        set_prop(host, h, "faultcode", Value::str(code));
        if let Some(ns) = ns {
            set_prop(host, h, "faultcodens", Value::str(ns));
        }
    }
    if let Some(a) = actor {
        set_prop(host, h, "faultactor", Value::str(a));
    }
    if let Some(d) = detail {
        set_prop(host, h, "detail", d);
    }
    if let Some(n) = name {
        set_prop(host, h, "_name", Value::str(n));
    }
    set_prop(host, h, "lang", Value::str(lang));
}

/// add_soap_fault_ex_en
fn add_soap_fault(
    host: &mut dyn Host,
    obj: &ObjectHandle,
    code: Option<&str>,
    string: Option<&[u8]>,
) -> R<Value> {
    let code = code.map(str::as_bytes);
    let fault = new_soap_fault(host, code, string, None, None, None, b"en")?;
    store_soap_fault(host, obj, fault.clone());
    Ok(fault)
}

/// The object's `__soap_fault`.
fn store_soap_fault(host: &mut dyn Host, obj: &ObjectHandle, fault: Value) {
    let class = if is_a(host, obj, "SoapClient") {
        "SoapClient"
    } else {
        "SoapServer"
    };
    let storage = PhpStr::from(format!("\0{class}\0__soap_fault").as_str());
    host.prop_store(obj, &storage, Some(fault));
}

fn is_soap_fault(host: &dyn Host, v: &Value) -> bool {
    is_a_value(host, v, "SoapFault")
}

// ---- the options of both sides ----

fn opt(options: Option<&PhpArray>, name: &str) -> Option<Value> {
    options?
        .get(&rhp_values::ArrayKey::from_bytes(name.as_bytes()))
        .map(crate::deref)
}

/// soap_create_typemap
fn create_typemap(host: &mut dyn Host, sdl: Option<&Sdl>, ht: &PhpArray) -> R<Option<Typemap>> {
    let mut typemap: Option<Table<EncodePtr>> = None;
    for entry in ht.values() {
        let entry = crate::deref(entry);
        let Value::Array(ht2) = &entry else {
            // (php names SoapHeader here)
            let given = crate::zend::zpp::zval_value_name(host, &entry);
            return Err(Thrown::type_error(format!(
                "SoapHeader::__construct(): \"typemap\" option must be of type array, {given} given"
            )));
        };
        let text = |name: &str| match opt(Some(ht2), name) {
            Some(Value::Str(s)) => Some(c_cut(s.as_bytes()).to_vec()),
            _ => None,
        };
        let Some(type_name) = text("type_name") else {
            continue;
        };
        let type_ns = text("type_ns");
        let enc = match &type_ns {
            Some(ns) => sdl::get_encoder(sdl, Some(ns), &type_name),
            None => sdl::get_encoder_ex(sdl, &type_name),
        };
        let known = enc.is_some();
        let enc = match enc {
            Some(e) => e,
            None => get_conversion(host, UNKNOWN_TYPE)?,
        };
        let (type_str, ns) = if known {
            (enc.type_str.clone(), enc.ns.clone())
        } else {
            (Some(xml::rcs(&type_name)), type_ns.as_deref().map(xml::rcs))
        };
        let mut new = Encode::new(enc.ty, type_str, ns, enc.to_zval, enc.to_xml);
        if known {
            new.set_sdl_type(enc.sdl_type().as_ref());
        }
        let old = enc.map.as_ref();
        let to_xml = opt(Some(ht2), "to_xml");
        let to_zval = opt(Some(ht2), "from_xml");
        if to_xml.is_some() {
            new.to_xml = ToXml::User;
        }
        if to_zval.is_some() {
            new.to_zval = ToZval::User;
        }
        new.map = Some(Mapping {
            to_xml: to_xml.or_else(|| old.and_then(|m| m.to_xml.clone())),
            to_zval: to_zval.or_else(|| old.and_then(|m| m.to_zval.clone())),
        });
        let key = match &type_ns {
            Some(ns) => [ns, &b":"[..], &type_name].concat(),
            None => type_name,
        };
        typemap
            .get_or_insert_with(Table::default)
            .update(&key, Rc::new(new));
    }
    Ok(typemap.map(Rc::new))
}

fn only_string_keys(a: &PhpArray) -> bool {
    a.keys().all(|k| matches!(k, rhp_values::ArrayKey::Str(_)))
}

// ---- SoapParam, SoapHeader, SoapFault, SoapVar ----

fn must_not_be_empty(method: &str, n: usize, arg: &str) -> Thrown {
    Thrown::error(
        "ValueError",
        format!("{method}(): Argument #{n} (${arg}) must not be empty"),
    )
}

fn is_empty(v: &Value) -> bool {
    matches!(v, Value::Str(s) if s.as_bytes().is_empty())
}

fn soap_param_construct(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    if is_empty(&args[1]) {
        return Err(must_not_be_empty("SoapParam::__construct", 2, "name"));
    }
    set_prop(host, this, "param_name", args[1].clone());
    set_prop(host, this, "param_data", args[0].clone());
    Ok(Value::Null)
}

fn soap_header_construct(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    const NAME: &str = "SoapHeader::__construct";
    if is_empty(&args[0]) {
        return Err(must_not_be_empty(NAME, 1, "namespace"));
    }
    if is_empty(&args[1]) {
        return Err(must_not_be_empty(NAME, 2, "name"));
    }
    set_prop(host, this, "namespace", args[0].clone());
    set_prop(host, this, "name", args[1].clone());
    if !matches!(args[2], Value::Null) {
        set_prop(host, this, "data", args[2].clone());
    }
    set_prop(host, this, "mustUnderstand", args[3].clone());
    let refuse = |msg: &str| {
        Err(Thrown::error(
            "ValueError",
            format!("{NAME}(): Argument #5 ($actor) {msg}"),
        ))
    };
    match &args[4] {
        Value::Str(s) if s.as_bytes().len() <= 2 => {
            return refuse("must be longer than 2 characters");
        }
        Value::Int(n) if !(SOAP_ACTOR_NEXT..=SOAP_ACTOR_UNLIMATERECEIVER).contains(n) => {
            return refuse(
                "must be one of SOAP_ACTOR_NEXT, SOAP_ACTOR_NONE, or SOAP_ACTOR_UNLIMATERECEIVER",
            );
        }
        Value::Null => {}
        actor => set_prop(host, this, "actor", actor.clone()),
    }
    Ok(Value::Null)
}

fn soap_fault_construct(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    let bytes = |v: &Value| match v {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        _ => None,
    };
    let (ns, code) = match &args[0] {
        Value::Array(a) if a.len() == 2 => {
            let at = |i| a.get(&rhp_values::ArrayKey::Int(i)).and_then(bytes);
            match (at(0), at(1)) {
                (Some(ns), Some(code)) => (Some(ns), Some(code)),
                _ => (None, None),
            }
        }
        v => (None, bytes(v)),
    };
    if !matches!(args[0], Value::Null) && code.as_ref().is_none_or(|c| c.is_empty()) {
        return Err(Thrown::error(
            "ValueError",
            "SoapFault::__construct(): Argument #1 ($code) is not a valid fault code",
        ));
    }
    // Delete previously set properties
    for name in ["faultstring", "lang"] {
        set_prop(host, this, name, Value::str(""));
    }
    for name in [
        "faultcode",
        "faultcodens",
        "faultactor",
        "detail",
        "_name",
        "headerfault",
    ] {
        set_prop(host, this, name, Value::Null);
    }
    let detail = (!matches!(args[3], Value::Null)).then(|| args[3].clone());
    set_soap_fault(
        host,
        this,
        ns.as_deref(),
        code.as_deref(),
        bytes(&args[1]).as_deref(),
        bytes(&args[2]).as_deref(),
        detail,
        bytes(&args[4]).filter(|n| !n.is_empty()).as_deref(),
        b"en",
    );
    if !matches!(args[5], Value::Null) {
        set_prop(host, this, "headerfault", args[5].clone());
    }
    Ok(Value::Null)
}

fn soap_fault_to_string(host: &mut dyn Host, this: &ObjectHandle) -> R<Value> {
    use crate::zend::zpp::{zval_get_long, zval_get_string};
    let prop = |name: &str| encoding::raw_prop_deref(this, name);
    let (code, string) = (prop("faultcode"), prop("faultstring"));
    let (file, line) = (prop("file"), prop("line"));
    let trace = host.call_method(this, b"gettraceasstring", vec![])?;
    let code = zval_get_string(host, &code)?;
    let string = zval_get_string(host, &string)?;
    let file = zval_get_string(host, &file)?;
    let line = zval_get_long(host, &line)?;
    let trace = zval_get_string(host, &trace)?;
    let trace: &[u8] = if trace.is_empty() {
        b"#0 {main}\n"
    } else {
        c_cut(&trace)
    };
    Ok(Value::str(
        [
            b"SoapFault exception: [",
            c_cut(&code),
            b"] ",
            c_cut(&string),
            b" in ",
            c_cut(&file),
            format!(":{line}\nStack trace:\n").as_bytes(),
            trace,
        ]
        .concat(),
    ))
}

fn soap_var_construct(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    let ty = match args[1] {
        Value::Int(n) => {
            let known = i32::try_from(n)
                .is_ok_and(|n| encoding::DEFAULTS.with(|d| d.all.iter().any(|e| e.ty == n)));
            if !known || n == END_KNOWN_TYPES as i64 {
                return Err(Thrown::error(
                    "ValueError",
                    "SoapVar::__construct(): Argument #2 ($encoding) is not a valid encoding",
                ));
            }
            n
        }
        _ => UNKNOWN_TYPE as i64,
    };
    set_prop(host, this, "enc_type", Value::Int(ty));
    if !matches!(args[0], Value::Null) {
        set_prop(host, this, "enc_value", args[0].clone());
    }
    let names = ["enc_stype", "enc_ns", "enc_name", "enc_namens"];
    for (name, v) in names.into_iter().zip(&args[2..]) {
        if !matches!(v, Value::Null) && !is_empty(v) {
            set_prop(host, this, name, v.clone());
        }
    }
    Ok(Value::Null)
}

// ---- registration ----

/// The `Soap\Url` of a client's connection.
struct UrlObject(PhpUri);
/// The `Soap\Sdl` of a client.
struct SdlObject(SdlPtr);

static NOT_CLONEABLE: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::None,
    ..ObjectHandlers::STD
};
static URL: ObjectHandlers = ObjectHandlers {
    cast_object: Some(url_cast_object),
    ..ObjectHandlers::OPAQUE
};

/// soap_url_cast_object
fn url_cast_object(
    _: &mut dyn Host,
    h: &ObjectHandle,
    target: object_handlers::CastTarget,
) -> R<Option<Value>> {
    let int = matches!(target, object_handlers::CastTarget::Int);
    Ok(int.then(|| Value::Int(h.borrow().id as i64)))
}

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "SoapClient",
        handlers: &NOT_CLONEABLE,
        create_object: true,
    },
    ClassHandlers {
        class: "SoapServer",
        handlers: &NOT_CLONEABLE,
        create_object: true,
    },
    ClassHandlers {
        class: "Soap\\Url",
        handlers: &URL,
        create_object: true,
    },
    ClassHandlers {
        class: "Soap\\Sdl",
        handlers: &ObjectHandlers::OPAQUE,
        create_object: true,
    },
];

/// soap.stub.php's classes.
pub const PRELUDE_PHP: &str = include_str!("prelude.php");

/// `__soap("Class::method", $this, ...)`
fn fn_soap(host: &mut dyn Host, args: &[Value]) -> R<Value> {
    let name = conv::to_str(&args[0]);
    let Some(this) = object_handlers::object_of(&args[1]) else {
        return Ok(Value::Null);
    };
    let this = &this;
    let raw = &args[2..];
    let args: Vec<Value> = raw.iter().map(crate::deref).collect();
    let args = &args[..];
    let (class, method) = std::str::from_utf8(name.as_bytes())
        .ok()
        .and_then(|n| n.split_once("::"))
        .unwrap_or_default();
    let running = String::from_utf8_lossy(name.as_bytes()).into_owned();
    let old = with(|g| g.method.replace(Some(running)));
    let r = match (class, method) {
        ("SoapParam", _) => soap_param_construct(host, this, args),
        ("SoapHeader", _) => soap_header_construct(host, this, args),
        ("SoapFault", "__construct") => soap_fault_construct(host, this, args),
        ("SoapFault", _) => soap_fault_to_string(host, this),
        ("SoapVar", _) => soap_var_construct(host, this, args),
        ("SoapServer", _) => server::call(host, method, this, args),
        _ => client::call(host, method, this, args),
    };
    with(|g| g.method.replace(old));
    r
}

/// `use_soap_error_handler(bool $enable = true): bool`
fn fn_use_soap_error_handler(host: &mut dyn Host, args: &[Value]) -> R<Value> {
    let on = crate::zend::zpp::bool_param(host, args, 0, "use_soap_error_handler", "enable", true)?;
    Ok(Value::Bool(with(|g| g.use_soap_error_handler.replace(on))))
}

/// `is_soap_fault(mixed $object): bool`
fn fn_is_soap_fault(host: &mut dyn Host, args: &[Value]) -> R<Value> {
    Ok(Value::Bool(is_soap_fault(host, &crate::deref(&args[0]))))
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("use_soap_error_handler", fn_use_soap_error_handler),
            ("is_soap_fault", fn_is_soap_fault),
        ],
    );
    crate::register_helpers(m, &[("__soap", fn_soap, 2, None)]);
}
