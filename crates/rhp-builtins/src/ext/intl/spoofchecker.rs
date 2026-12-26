//! `Spoofchecker`, ported from php-src ext/intl/spoofchecker/ onto ICU's
//! `uspoof`.

use std::cell::{Cell, RefCell};
use std::ffi::c_char;
use std::rc::Rc;

use rhp_values::Value;

use super::common::{self, Call};
use super::error::{self, IntlError};
use super::sys::{self, USpoofCheckResult, USpoofChecker};
use super::{class_int, cpp, u_error_name};
use crate::zend::object_handlers::{self, CloneObj, ObjectHandlers};
use crate::{Host, Thrown};
use rhp_values::ObjectHandle;

pub(super) static HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::Custom(clone_obj),
    ..ObjectHandlers::STD
};

pub(super) const SPEC: common::ClassSpec = common::ClassSpec {
    name: "Spoofchecker",
    helper: "__spoof",
    props: "",
};

/// `Spoofchecker_object`.
#[derive(Default)]
pub(super) struct SpoofObj {
    err: RefCell<IntlError>,
    uspoof: Cell<usize>,
    res: Cell<usize>,
}

impl SpoofObj {
    fn uspoof(&self) -> *mut USpoofChecker {
        self.uspoof.get() as *mut USpoofChecker
    }
    fn res(&self) -> *mut USpoofCheckResult {
        self.res.get() as *mut USpoofCheckResult
    }
}

impl Drop for SpoofObj {
    fn drop(&mut self) {
        // SAFETY: what this object owns.
        unsafe {
            if !self.uspoof().is_null() {
                sys::uspoof_close(self.uspoof());
            }
            if !self.res().is_null() {
                sys::uspoof_closeCheckResult(self.res());
            }
        }
    }
}

/// `spoofchecker_clone_obj`.
fn clone_obj(_host: &mut dyn Host, src: &ObjectHandle, dst: &ObjectHandle) -> Result<(), Thrown> {
    let from = common::state::<SpoofObj>(src);
    let to = Rc::new(SpoofObj::default());
    object_handlers::set_payload(dst, to.clone());
    if from.uspoof().is_null() {
        return Err(Thrown::error(
            "Error",
            "Cannot clone uninitialized SpoofChecker",
        ));
    }
    let mut status = sys::U_ZERO_ERROR;
    // SAFETY: a live checker.
    let c = unsafe { sys::uspoof_clone(from.uspoof(), &mut status) };
    if sys::failure(status) {
        return Err(Thrown::error("Error", "Failed to clone SpoofChecker"));
    }
    to.uspoof.set(c as usize);
    Ok(())
}

fn warn_status(host: &mut dyn Host, f: &str, code: sys::UErrorCode) -> Result<(), Thrown> {
    host.emit_diagnostic(
        crate::E_WARNING,
        &rhp_values::text::bytes(&format!("{f}(): ({code}) {}", u_error_name(code))),
    )
}

/// The text direction argument (`UBiDiDirection`).
fn direction(call: &Call) -> Result<i32, Thrown> {
    let d = call.long(0, 0);
    // UBIDI_LTR and UBIDI_RTL (no class constants with an ICU before 74).
    if !matches!(d, 0 | 1) {
        return Err(call.value_error(0, "must be either Spoofchecker::LTR or Spoofchecker::RTL"));
    }
    Ok(d as i32)
}

/// `spoofchecker_skeleton`: runs an ICU skeleton function over a UTF-8
/// string, first for the size of its result.
fn skeleton(
    host: &mut dyn Host,
    f: &str,
    co: &SpoofObj,
    s: &[u8],
    get: impl Fn(*mut c_char, i32, *mut sys::UErrorCode) -> i32,
) -> Result<Value, Thrown> {
    let utf16 = if s.len() > i32::MAX as usize {
        Err(sys::U_BUFFER_OVERFLOW_ERROR)
    } else {
        super::utf8_to_utf16(s).map(drop)
    };
    if let Err(st) = utf16 {
        error::errors_set(
            host,
            &co.err,
            f,
            st,
            "Failed to convert input string to UTF-16",
        )?;
        return Ok(Value::Bool(false));
    }
    let mut status = sys::U_ZERO_ERROR;
    let mut len = get(std::ptr::null_mut(), 0, &mut status);
    let mut out = Vec::new();
    if !sys::failure(status) || status == sys::U_BUFFER_OVERFLOW_ERROR {
        out = vec![0u8; len.max(0) as usize + 1];
        status = sys::U_ZERO_ERROR;
        len = get(out.as_mut_ptr().cast(), out.len() as i32, &mut status);
    }
    if sys::failure(status) {
        error::errors_set(host, &co.err, f, status, "Failed to generate skeleton")?;
        return Ok(Value::Bool(false));
    }
    out.truncate(len.max(0) as usize);
    Ok(Value::str(out))
}

/// `__spoof(method, argc, $this, ...args)`.
pub(super) fn fn_helper(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let call = Call::new("Spoofchecker", args, &[]);
    error::error_reset();
    let this = call.this.clone().expect("$this");
    let co = common::state_of::<SpoofObj>(&this).expect("an object");
    co.err.borrow_mut().reset();
    if call.name == "__construct" {
        if call.argc > 0 {
            return Err(Thrown::error(
                "ArgumentCountError",
                format!(
                    "Spoofchecker::__construct() expects exactly 0 arguments, {} given",
                    call.argc
                ),
            ));
        }
        if !co.uspoof().is_null() {
            return Err(Thrown::error(
                "Error",
                "Spoofchecker object is already constructed",
            ));
        }
        let mut status = sys::U_ZERO_ERROR;
        // SAFETY: plain ICU calls on the new checker.
        unsafe {
            let c = sys::uspoof_open(&mut status);
            co.uspoof.set(c as usize);
            if sys::failure(status) {
                co.err.borrow_mut().code = status;
                return Err(Thrown::error(
                    "IntlException",
                    "Spoofchecker::__construct(): unable to open ICU Spoof Checker",
                ));
            }
            sys::uspoof_setRestrictionLevel(
                c,
                class_int("Spoofchecker", "HIGHLY_RESTRICTIVE") as i32,
            );
            let r = sys::uspoof_openCheckResult(&mut status);
            co.res.set(r as usize);
        }
        co.err.borrow_mut().code = status;
        return Ok(Value::Null);
    }
    if co.uspoof().is_null() {
        return Err(Thrown::error("Error", "Found unconstructed Spoofchecker"));
    }
    let c = co.uspoof();
    let mut status = sys::U_ZERO_ERROR;
    match call.name {
        "isSuspicious" => {
            let text = call.bytes(0);
            // SAFETY: a live checker and result; the text's bytes.
            let ret = unsafe {
                sys::uspoof_check2UTF8(
                    c,
                    text.as_ptr().cast(),
                    text.len() as i32,
                    co.res(),
                    &mut status,
                )
            };
            if sys::failure(status) {
                co.err.borrow_mut().code = status;
                error::error_set_code(status);
                warn_status(host, &call.fname, status)?;
                // SAFETY: the live result.
                let errmask = unsafe { sys::uspoof_getCheckResultChecks(co.res(), &mut status) };
                if errmask != ret {
                    host.emit_diagnostic(
                        crate::E_WARNING,
                        &rhp_values::text::bytes(&format!(
                            "{}(): unexpected error ({ret}), does not relate to the flags passed to setChecks ({errmask})",
                            call.fname
                        )
                        ))?;
                }
                return Ok(Value::Bool(true));
            }
            if let Some(r) = call.reference(1) {
                common::assign_ref(host, &r, Value::Int(ret as i64))?;
            }
            Ok(Value::Bool(ret != 0))
        }
        "getSkeleton" => {
            let s = call.bytes(0);
            // SAFETY: a live checker; the text's bytes.
            skeleton(host, &call.fname, &co, &s, |dest, cap, status| unsafe {
                sys::uspoof_getSkeletonUTF8(
                    c,
                    0,
                    s.as_ptr().cast(),
                    s.len() as i32,
                    dest,
                    cap,
                    status,
                )
            })
        }
        "getBidiSkeleton" => {
            let dir = direction(&call)?;
            let s = call.bytes(1);
            // SAFETY: a live checker; the text's bytes.
            skeleton(host, &call.fname, &co, &s, |dest, cap, status| unsafe {
                cpp::rhp_spoof_bidi_skeleton(
                    c,
                    dir,
                    s.as_ptr().cast(),
                    s.len() as i32,
                    dest,
                    cap,
                    status,
                )
            })
        }
        "areConfusable" | "areBidiConfusable" => {
            let bidi = call.name == "areBidiConfusable";
            let dir = if bidi { direction(&call)? } else { 0 };
            let first = bidi as usize;
            let s1 = call.bytes(first);
            let s2 = call.bytes(first + 1);
            let mut ret = 0;
            if s1.len() > i32::MAX as usize || s2.len() > i32::MAX as usize {
                status = sys::U_BUFFER_OVERFLOW_ERROR;
            } else if bidi {
                // SAFETY: a live checker; both strings' bytes.
                ret = unsafe {
                    cpp::rhp_spoof_bidi_confusable(
                        c,
                        dir,
                        s1.as_ptr().cast(),
                        s1.len() as i32,
                        s2.as_ptr().cast(),
                        s2.len() as i32,
                        &mut status,
                    )
                };
            } else {
                // SAFETY: as above.
                ret = unsafe {
                    sys::uspoof_areConfusableUTF8(
                        c,
                        s1.as_ptr().cast(),
                        s1.len() as i32,
                        s2.as_ptr().cast(),
                        s2.len() as i32,
                        &mut status,
                    )
                };
            }
            if sys::failure(status) {
                co.err.borrow_mut().code = status;
                error::error_set_code(status);
                warn_status(host, &call.fname, status)?;
                return Ok(Value::Bool(true));
            }
            if let Some(r) = call.reference(first + 2) {
                common::assign_ref(host, &r, Value::Int(ret as i64))?;
            }
            Ok(Value::Bool(ret != 0))
        }
        "setAllowedLocales" => {
            let locales = super::c_string(&call.bytes(0));
            // SAFETY: a live checker, a C string.
            unsafe { sys::uspoof_setAllowedLocales(c, locales.as_ptr(), &mut status) };
            if sys::failure(status) {
                co.err.borrow_mut().code = status;
                error::error_set_code(status);
                warn_status(host, &call.fname, status)?;
            }
            Ok(Value::Null)
        }
        "setChecks" => {
            let checks = call.long(0, 0);
            // SAFETY: a live checker.
            unsafe { sys::uspoof_setChecks(c, checks as i32, &mut status) };
            if sys::failure(status) {
                co.err.borrow_mut().code = status;
                error::error_set_code(status);
                warn_status(host, &call.fname, status)?;
            }
            Ok(Value::Null)
        }
        "setRestrictionLevel" => {
            let level = call.long(0, 0);
            let ok = [
                "ASCII",
                "SINGLE_SCRIPT_RESTRICTIVE",
                "HIGHLY_RESTRICTIVE",
                "MODERATELY_RESTRICTIVE",
                "MINIMALLY_RESTRICTIVE",
                "UNRESTRICTIVE",
            ]
            .iter()
            .any(|n| class_int("Spoofchecker", n) == level);
            if !ok {
                return Err(call.value_error(
                    0,
                    "must be one of Spoofchecker::ASCII, Spoofchecker::SINGLE_SCRIPT_RESTRICTIVE, \
                     Spoofchecker::HIGHLY_RESTRICTIVE, Spoofchecker::MODERATELY_RESTRICTIVE, \
                     Spoofchecker::MINIMALLY_RESTRICTIVE, or Spoofchecker::UNRESTRICTIVE",
                ));
            }
            // SAFETY: a live checker.
            unsafe { sys::uspoof_setRestrictionLevel(c, level as i32) };
            Ok(Value::Null)
        }
        "setAllowedChars" => {
            let pattern = call.bytes(0);
            let option = call.long(1, 0);
            if pattern.len() > i32::MAX as usize {
                return Err(call.value_error(
                    0,
                    &format!("must be less than or equal to {} bytes long", i32::MAX),
                ));
            }
            if pattern.first() != Some(&b'[') || pattern.last() != Some(&b']') {
                return Err(call.value_error(
                    0,
                    "must be a valid regular expression character set pattern",
                ));
            }
            let Some(up) = common::to_utf16(&pattern, &mut status) else {
                co.err.borrow_mut().code = status;
                return Err(call.value_error(
                    0,
                    &format!(
                        "string conversion to unicode encoding failed ({status}) {}",
                        u_error_name(status)
                    ),
                ));
            };
            let ignore = class_int("Spoofchecker", "IGNORE_SPACE");
            let ci = class_int("Spoofchecker", "CASE_INSENSITIVE");
            let acm = class_int("Spoofchecker", "ADD_CASE_MAPPINGS");
            let sci = class_int("Spoofchecker", "SIMPLE_CASE_INSENSITIVE");
            if option != 0
                && option != ignore
                && option != (ignore | sci)
                && option != (ignore | ci)
                && option != (ignore | acm)
            {
                return Err(call.value_error(
                    1,
                    "must be a valid pattern option, 0 or (SpoofChecker::IGNORE_SPACE|(<none> or \
                     SpoofChecker::CASE_INSENSITIVE or SpoofChecker::ADD_CASE_MAPPINGS or \
                     SpoofChecker::SIMPLE_CASE_INSENSITIVE))",
                ));
            }
            // SAFETY: a fresh set, the pattern's units, a live checker.
            unsafe {
                let set = sys::uset_openEmpty();
                sys::uset_applyPattern(
                    set,
                    up.as_ptr(),
                    up.len() as i32,
                    option as u32,
                    &mut status,
                );
                if sys::failure(status) {
                    sys::uset_close(set);
                    co.err.borrow_mut().code = status;
                    return Err(call.value_error(
                        0,
                        &format!(
                            "must be a valid regular expression character set pattern ({status}) {}",
                            u_error_name(status)
                        ),
                    ));
                }
                sys::uset_compact(set);
                sys::uspoof_setAllowedChars(c, set, &mut status);
                sys::uset_close(set);
            }
            if sys::failure(status) {
                co.err.borrow_mut().code = status;
                error::error_set_code(status);
                warn_status(host, &call.fname, status)?;
            }
            Ok(Value::Null)
        }
        other => Err(super::common::not_implemented("Spoofchecker", other)),
    }
}
