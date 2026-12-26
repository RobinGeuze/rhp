//! `Openssl\Session` and `Openssl\Psk`: the TLS session and pre-shared key
//! classes of ext/openssl/openssl.c. The declarations are the prelude's;
//! a session's `SSL_SESSION` is the object's payload.

use std::ptr;
use std::rc::Rc;

use rhp_values::{ArrayKey, ObjectHandle, PhpArray, PhpStr, Thrown, Value};

use super::sys;
use crate::zend::object_handlers;
use crate::Host;

pub(super) const SESSION_CLASS: &str = "Openssl\\Session";
const PSK_CLASS: &str = "Openssl\\Psk";
const EXCEPTION_CLASS: &str = "Openssl\\OpensslException";

/// `PHP_OPENSSL_PSK_MAX_IDENTITY_LEN`.
pub(super) const PSK_MAX_IDENTITY_LEN: usize = 128;

const ENCODING_DER: i64 = 0;
const ENCODING_PEM: i64 = 2;

/// An owned reference to an `SSL_SESSION`.
pub(super) struct SessionRef(*mut sys::SSL_SESSION);

impl SessionRef {
    /// Take the reference `p` holds (`None` for NULL).
    pub fn own(p: *mut sys::SSL_SESSION) -> Option<SessionRef> {
        (!p.is_null()).then_some(SessionRef(p))
    }

    /// A new reference to the session `p` points at.
    pub fn share(p: *mut sys::SSL_SESSION) -> Option<SessionRef> {
        if p.is_null() || unsafe { sys::SSL_SESSION_up_ref(p) } != 1 {
            return None;
        }
        Some(SessionRef(p))
    }

    pub fn ptr(&self) -> *mut sys::SSL_SESSION {
        self.0
    }

    /// Give the reference away.
    pub fn release(self) -> *mut sys::SSL_SESSION {
        let p = self.0;
        std::mem::forget(self);
        p
    }

    /// `SSL_SESSION_get_id`.
    pub fn id(&self) -> &[u8] {
        session_id(self.0)
    }

    fn pem(&self) -> Option<Vec<u8>> {
        let bio = super::mem_bio();
        if bio.is_null() || unsafe { sys::PEM_write_bio_SSL_SESSION(bio.p, self.0) } == 0 {
            return None;
        }
        Some(super::bio_bytes(bio.p))
    }

    fn from_pem(data: &[u8]) -> Option<SessionRef> {
        let bio = super::mem_buf(data);
        if bio.is_null() {
            return None;
        }
        SessionRef::own(unsafe {
            sys::PEM_read_bio_SSL_SESSION(bio.p, ptr::null_mut(), None, ptr::null_mut())
        })
    }
}

impl Drop for SessionRef {
    fn drop(&mut self) {
        unsafe { sys::SSL_SESSION_free(self.0) };
    }
}

/// `SSL_SESSION_get_id`, for as long as the session lives.
pub(super) fn session_id<'a>(s: *const sys::SSL_SESSION) -> &'a [u8] {
    let mut len = 0;
    let p = unsafe { sys::SSL_SESSION_get_id(s, &mut len) };
    if p.is_null() {
        return b"";
    }
    unsafe { std::slice::from_raw_parts(p, len as usize) }
}

/// Whether `v` is an object of the final class `class`.
fn is_a(host: &dyn Host, v: &Value, class: &str) -> bool {
    matches!(v, Value::Object(_))
        && host
            .object_class_name(v)
            .is_some_and(|n| n == class.as_bytes())
}

/// `php_openssl_is_session_ce`.
pub(super) fn is_session(host: &dyn Host, v: &Value) -> bool {
    is_a(host, v, SESSION_CLASS)
}

/// `php_openssl_session_from_zval`: `None` for an object never initialized.
pub(super) fn session_of(v: &Value) -> Option<Rc<SessionRef>> {
    object_handlers::payload::<SessionRef>(v)
}

/// `php_openssl_is_psk_ce`.
pub(super) fn is_psk(host: &dyn Host, v: &Value) -> bool {
    is_a(host, v, PSK_CLASS)
}

/// `php_openssl_psk_get_psk` / `_get_identity`: `None` unless a string, an
/// Error for an object never initialized.
pub(super) fn psk_prop(host: &dyn Host, psk: &Value, name: &str) -> Result<Option<PhpStr>, Thrown> {
    match host.object_prop(psk, name.as_bytes()) {
        Some(Value::Str(s)) => Ok(Some(s)),
        None | Some(Value::Undef) => Err(Thrown::error(
            "Error",
            format!(
                "Typed property {PSK_CLASS}::${name} must not be accessed before initialization"
            ),
        )),
        Some(_) => Ok(None),
    }
}

/// Give `h` its session and the `id` that shows it.
fn attach(host: &mut dyn Host, h: &ObjectHandle, session: SessionRef) {
    let id = Value::str(session.id());
    host.prop_store(h, &PhpStr::from("id"), Some(id));
    object_handlers::set_payload(h, Rc::new(session));
}

/// `php_openssl_session_object_init`.
pub(super) fn session_object(host: &mut dyn Host, session: SessionRef) -> Result<Value, Thrown> {
    let Some(v) = host.instantiate(SESSION_CLASS.as_bytes(), Vec::new()) else {
        return Err(Thrown::unsupported(
            SESSION_CLASS,
            "host cannot instantiate internal classes",
        ));
    };
    if let Some(h) = object_handlers::object_of(&v) {
        attach(host, &h, session);
    }
    Ok(v)
}

/// `zend_throw_exception(php_openssl_exception_ce, message, 0)`.
fn failed(message: &str) -> Thrown {
    Thrown::error(EXCEPTION_CLASS, message)
}

fn bad_format(method: &str, arg: u32) -> Thrown {
    let msg = format!(
        "{SESSION_CLASS}::{method}(): Argument #{arg} ($format) must be OPENSSL_ENCODING_DER or OPENSSL_ENCODING_PEM"
    );
    Thrown::error("ValueError", msg)
}

fn str_or_null(s: Option<&[u8]>) -> Value {
    s.map_or(Value::Null, Value::str)
}

/// `Openssl\Session::export`.
fn export(s: &SessionRef, format: i64) -> Result<Value, Thrown> {
    match format {
        ENCODING_DER => {
            let len = unsafe { sys::i2d_SSL_SESSION(s.ptr(), ptr::null_mut()) };
            if len <= 0 {
                return Err(failed("Failed to export session"));
            }
            let mut out = vec![0u8; len as usize];
            let mut p = out.as_mut_ptr();
            unsafe { sys::i2d_SSL_SESSION(s.ptr(), &mut p) };
            Ok(Value::str(out))
        }
        ENCODING_PEM => match s.pem() {
            Some(pem) => Ok(Value::str(pem)),
            None => Err(failed("Failed to export session as PEM")),
        },
        _ => Err(bad_format("export", 1)),
    }
}

/// `Openssl\Session::import`.
fn import(host: &mut dyn Host, data: &[u8], format: i64) -> Result<Value, Thrown> {
    super::init();
    let session = match format {
        ENCODING_DER => {
            let mut p = data.as_ptr();
            SessionRef::own(unsafe {
                sys::d2i_SSL_SESSION(ptr::null_mut(), &mut p, data.len() as std::ffi::c_long)
            })
        }
        ENCODING_PEM => SessionRef::from_pem(data),
        _ => return Err(bad_format("import", 2)),
    };
    match session {
        Some(s) => session_object(host, s),
        None => Err(failed("Failed to import session data")),
    }
}

/// `Openssl\Session::__unserialize`.
fn unserialize(host: &mut dyn Host, h: &ObjectHandle, data: &Value) -> Result<(), Thrown> {
    if object_handlers::payload_of::<SessionRef>(h).is_some() {
        return Err(Thrown::error(
            "Error",
            "Cannot call Openssl\\Session::__unserialize() on an already-initialized session",
        ));
    }
    let pem = match data {
        Value::Array(a) => a.get(&ArrayKey::from_bytes(b"pem")),
        _ => None,
    };
    // (php does not look through a reference here)
    let Some(Value::Str(pem)) = pem else {
        return Err(failed("Invalid serialization data"));
    };
    super::init();
    let Some(session) = SessionRef::from_pem(pem.as_bytes()) else {
        return Err(failed("Failed to unserialize session"));
    };
    attach(host, h, session);
    Ok(())
}

/// `__openssl_session($method, ...)`: the methods of `Openssl\Session`,
/// `$this` first except for the static `import`.
fn fn_openssl_session(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = super::arg(args, 0);
    let Value::Str(method) = &method else {
        return Ok(Value::Null);
    };
    let int = |i: usize| match super::arg(args, i) {
        Value::Int(n) => n,
        _ => ENCODING_PEM,
    };
    if method.as_bytes() == b"import" {
        let Value::Str(data) = super::arg(args, 1) else {
            return Ok(Value::Null);
        };
        return import(host, data.as_bytes(), int(2));
    }
    let Some(h) = args.get(1).and_then(object_handlers::object_of) else {
        return Ok(Value::Null);
    };
    if method.as_bytes() == b"__unserialize" {
        return unserialize(host, &h, &super::arg(args, 2)).map(|()| Value::Null);
    }
    // PHP_OPENSSL_SESSION_CHECK
    let Some(s) = object_handlers::payload_of::<SessionRef>(&h) else {
        return Err(failed("Session is not valid"));
    };
    let p = s.ptr();
    Ok(match method.as_bytes() {
        b"export" => return export(&s, int(2)),
        b"isResumable" => Value::Bool(unsafe { sys::SSL_SESSION_is_resumable(p) } != 0),
        b"getTimeout" => Value::Int(unsafe { sys::SSL_SESSION_get_timeout(p) } as i64),
        // (php calls SSL_SESSION_get_time_ex on OpenSSL 3.3 and later; the
        // older one answers the same with a 64-bit long)
        b"getCreatedAt" => Value::Int(unsafe { sys::SSL_SESSION_get_time(p) } as i64),
        b"getProtocol" => str_or_null(match unsafe { sys::SSL_SESSION_get_protocol_version(p) } {
            sys::TLS1_3_VERSION => Some(b"TLSv1.3"),
            sys::TLS1_2_VERSION => Some(b"TLSv1.2"),
            sys::TLS1_1_VERSION => Some(b"TLSv1.1"),
            sys::TLS1_VERSION => Some(b"TLSv1.0"),
            _ => None,
        }),
        b"getCipher" => {
            let c = unsafe { sys::SSL_SESSION_get0_cipher(p) };
            str_or_null(
                (!c.is_null()).then(|| super::cstr_bytes(unsafe { sys::SSL_CIPHER_get_name(c) })),
            )
        }
        b"hasTicket" => Value::Bool(unsafe { sys::SSL_SESSION_has_ticket(p) } != 0),
        b"getTicketLifetimeHint" => {
            if unsafe { sys::SSL_SESSION_has_ticket(p) } == 0 {
                return Ok(Value::Null);
            }
            Value::Int(unsafe { sys::SSL_SESSION_get_ticket_lifetime_hint(p) } as i64)
        }
        b"__serialize" => match s.pem() {
            Some(pem) => {
                let mut a = PhpArray::new();
                a.insert(ArrayKey::from_bytes(b"pem"), Value::str(pem));
                Value::Array(a)
            }
            None => return Err(failed("Failed to serialize session")),
        },
        _ => Value::Null,
    })
}

pub(super) fn register(m: &mut crate::Registry) {
    crate::register_helpers(m, &[("__openssl_session", fn_openssl_session, 2, Some(3))]);
}
