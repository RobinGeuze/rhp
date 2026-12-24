//! intl's error state (intl_error.c): the global error behind
//! `intl_get_error_code()`/`intl_get_error_message()`, each object's own
//! (`getErrorCode()`/`getErrorMessage()`), and what `intl.error_level`
//! and `intl.use_exceptions` add to a global error's message.

use std::cell::{Cell, RefCell};
use std::ffi::CStr;

use super::sys::{self, UErrorCode};
use crate::{Host, Thrown};

/// `intl_error`: a code and an optional message, already prefixed with
/// the function that set it.
#[derive(Default)]
pub(crate) struct IntlError {
    pub(crate) code: UErrorCode,
    pub(crate) msg: Option<Vec<u8>>,
}

impl IntlError {
    /// `intl_error_get_message`.
    pub(crate) fn message(&self) -> Vec<u8> {
        let name = u_error_name(self.code);
        match &self.msg {
            Some(m) => [m.as_slice(), b": ", name.as_bytes()].concat(),
            None => name.into_bytes(),
        }
    }

    /// `intl_error_reset(err)`.
    pub(crate) fn reset(&mut self) {
        self.code = sys::U_ZERO_ERROR;
        self.msg = None;
    }
}

thread_local! {
    static ERR: RefCell<IntlError> = const { RefCell::new(IntlError { code: 0, msg: None }) };
    /// Set while a constructor runs: php's `__construct` methods force
    /// `use_exceptions` on and `error_level` off.
    static CTOR: Cell<bool> = const { Cell::new(false) };
}

/// ICU's `u_errorName`.
pub(crate) fn u_error_name(code: UErrorCode) -> String {
    // SAFETY: u_errorName returns a static string for every code.
    unsafe { CStr::from_ptr(sys::u_errorName(code)) }
        .to_string_lossy()
        .into_owned()
}

/// `intl_error_get_code(NULL)`.
pub(crate) fn error_code() -> UErrorCode {
    ERR.with(|e| e.borrow().code)
}

/// `intl_error_get_message(NULL)`.
pub(crate) fn error_message() -> Vec<u8> {
    ERR.with(|e| e.borrow().message())
}

/// `intl_error_reset(NULL)`.
pub(crate) fn error_reset() {
    ERR.with(|e| e.borrow_mut().reset());
}

/// `intl_error_set_code(NULL, code)`.
pub(crate) fn error_set_code(code: UErrorCode) {
    ERR.with(|e| e.borrow_mut().code = code);
}

/// Runs a constructor body with php's forced settings.
pub(crate) fn in_ctor<T>(f: impl FnOnce() -> T) -> T {
    let old = CTOR.with(|c| c.replace(true));
    let r = f();
    CTOR.with(|c| c.set(old));
    r
}

fn error_level() -> i64 {
    if CTOR.with(Cell::get) {
        return 0;
    }
    match crate::ini_value(b"intl.error_level") {
        Some(Some(v)) => crate::ini_parse_quantity(&v),
        _ => 0,
    }
}

fn use_exceptions() -> bool {
    CTOR.with(Cell::get)
        || matches!(crate::ini_value(b"intl.use_exceptions"), Some(Some(v)) if crate::ini_parse_bool(&v))
}

/// `intl_error_set_custom_msg(NULL, msg)`: the global message, raised as
/// php's `intl.error_level` diagnostic and thrown as an IntlException when
/// `intl.use_exceptions` is on. The exception is held for when the
/// builtin returns, as php's is; a user error handler's is returned.
pub(crate) fn set_custom_msg(
    host: &mut dyn Host,
    fname: &str,
    msg: impl AsRef<[u8]>,
) -> Result<(), Thrown> {
    let prefixed = prefix(fname, msg.as_ref());
    let level = error_level();
    if level != 0 {
        host.emit_diagnostic(level, &prefixed)?;
    }
    if use_exceptions() {
        let t = error_bytes(host, "IntlException", &prefixed);
        host.set_pending_throw(t);
    }
    ERR.with(|e| e.borrow_mut().msg = Some(prefixed));
    Ok(())
}

fn prefix(fname: &str, msg: &[u8]) -> Vec<u8> {
    [fname.as_bytes(), b"(): ", msg].concat()
}

/// `class` with message `msg`, which may be any bytes (an argument echoed
/// back): a [`Thrown::Error`] holds only UTF-8, so other text is given to a
/// new object.
pub(super) fn error_bytes(host: &mut dyn Host, class: &'static str, msg: &[u8]) -> Thrown {
    if let Ok(m) = std::str::from_utf8(msg) {
        return Thrown::error(class, m);
    }
    match host.reflect_new_instance(
        class.as_bytes(),
        vec![rhp_values::Value::str(msg.to_vec())],
        true,
    ) {
        Ok(rhp_values::Value::Object(h)) => Thrown::Object(h),
        Ok(_) => Thrown::error(class, String::from_utf8_lossy(msg)),
        Err(t) => t,
    }
}

/// `zend_argument_value_error(n, "\"%s\" is invalid", locale)`.
pub(super) fn invalid_locale(host: &mut dyn Host, fname: &str, n: usize, locale: &CStr) -> Thrown {
    let head = format!("{fname}(): Argument #{n} ($locale) \"");
    let msg = [head.as_bytes(), locale.to_bytes(), b"\" is invalid"].concat();
    error_bytes(host, "ValueError", &msg)
}

/// `intl_error_set(NULL, code, msg)`.
pub(crate) fn set(
    host: &mut dyn Host,
    fname: &str,
    code: UErrorCode,
    msg: impl AsRef<[u8]>,
) -> Result<(), Thrown> {
    error_set_code(code);
    set_custom_msg(host, fname, msg)
}

/// `intl_errors_set_custom_msg(err, msg)`: the object's message, then the
/// global one.
pub(crate) fn errors_set_custom_msg(
    host: &mut dyn Host,
    err: &RefCell<IntlError>,
    fname: &str,
    msg: impl AsRef<[u8]>,
) -> Result<(), Thrown> {
    err.borrow_mut().msg = Some(prefix(fname, msg.as_ref()));
    set_custom_msg(host, fname, msg)
}

/// `intl_errors_set_code(err, code)`.
pub(crate) fn errors_set_code(err: &RefCell<IntlError>, code: UErrorCode) {
    err.borrow_mut().code = code;
    error_set_code(code);
}

/// `INTL_METHOD_CHECK_STATUS(obj, msg)`: copies the object's code to the
/// global error; on a failure sets both messages and answers true (the
/// caller returns false).
pub(crate) fn check_status(
    host: &mut dyn Host,
    err: &RefCell<IntlError>,
    fname: &str,
    msg: impl AsRef<[u8]>,
) -> Result<bool, Thrown> {
    let code = err.borrow().code;
    error_set_code(code);
    if sys::failure(code) {
        errors_set_custom_msg(host, err, fname, msg)?;
        return Ok(true);
    }
    Ok(false)
}

/// `INTL_CHECK_STATUS(status, msg)` (global only): true on a failure.
pub(crate) fn check_global(
    host: &mut dyn Host,
    status: UErrorCode,
    fname: &str,
    msg: impl AsRef<[u8]>,
) -> Result<bool, Thrown> {
    error_set_code(status);
    if sys::failure(status) {
        set_custom_msg(host, fname, msg)?;
        return Ok(true);
    }
    Ok(false)
}

/// The deprecation `OnUpdateErrorLevel` raises for a non-zero
/// `intl.error_level`.
pub(crate) const ERROR_LEVEL_DEPRECATION: &str = "Using a value different than 0 for intl.error_level is deprecated, \
     as the intl.error_level INI setting is deprecated. Instead the intl.use_exceptions INI setting \
     should be enabled to throw exceptions on errors or intl_get_error_code()/intl_get_error_message() \
     should be used to manually deal with errors";

/// `intl_errors_set(err, code, msg)`.
pub(crate) fn errors_set(
    host: &mut dyn Host,
    err: &RefCell<IntlError>,
    fname: &str,
    code: UErrorCode,
    msg: impl AsRef<[u8]>,
) -> Result<(), Thrown> {
    errors_set_code(err, code);
    errors_set_custom_msg(host, err, fname, msg)
}

/// `intl_parse_error_to_string`.
pub(crate) fn parse_error_to_string(pe: &sys::UParseError) -> String {
    let ctx = |c: &[u16]| {
        let end = c.iter().position(|&u| u == 0).unwrap_or(c.len());
        String::from_utf8_lossy(&super::utf16_to_utf8(&c[..end]).unwrap_or_default()).into_owned()
    };
    let mut ret = String::from("parse error ");
    let mut any = false;
    if pe.line > 0 {
        ret.push_str(&format!("on line {}", pe.line));
        any = true;
    }
    if pe.offset >= 0 {
        ret.push_str(if any { ", " } else { "at " });
        ret.push_str(&format!("offset {}", pe.offset));
        any = true;
    }
    if pe.pre_context[0] != 0 {
        if any {
            ret.push_str(", ");
        }
        ret.push_str(&format!("after \"{}\"", ctx(&pe.pre_context)));
        any = true;
    }
    if pe.post_context[0] != 0 {
        if any {
            ret.push_str(", ");
        }
        ret.push_str(&format!("before or at \"{}\"", ctx(&pe.post_context)));
        any = true;
    }
    if !any {
        return "no parse error".into();
    }
    ret
}
