//! `IntlNumberRangeFormatter`, ported from php-src
//! ext/intl/rangeformatter/rangeformatter_class.cpp onto ICU's
//! `NumberRangeFormatter`.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use rhp_values::Value;

use super::common::{self, Call};
use super::error::{self, IntlError};
use super::{class_int, cpp, sys};
use crate::zend::object_handlers::ObjectHandlers;
use crate::{Host, Thrown};

pub(super) static HANDLERS: ObjectHandlers = ObjectHandlers::UNCLONEABLE;

pub(super) const SPEC: common::ClassSpec = common::ClassSpec {
    name: CLASS,
    helper: "__rangefmt",
    props: "",
};

const CLASS: &str = "IntlNumberRangeFormatter";

/// `IntlNumberRangeFormatter_object`.
#[derive(Default)]
pub(super) struct RangeFmtObj {
    err: RefCell<IntlError>,
    fmt: Cell<usize>,
}

impl RangeFmtObj {
    fn ptr(&self) -> *mut c_void {
        self.fmt.get() as *mut c_void
    }
}

impl Drop for RangeFmtObj {
    fn drop(&mut self) {
        // SAFETY: the formatter this object owns, or NULL.
        unsafe { cpp::rhp_rangefmt_delete(self.ptr()) };
    }
}

/// `__rangefmt(method, argc, $this, ...args)`.
pub(super) fn fn_helper(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let call = Call::new(CLASS, args, &[]);
    if call.name == "createFromSkeleton" {
        return create(host, &call);
    }
    let this = call.this.clone().expect("$this");
    let rf = common::state_of::<RangeFmtObj>(&this).expect("an object");
    match call.name {
        "__construct" => {
            let class = host.object_class_name(&this).unwrap_or_default();
            Err(Thrown::error(
                "Error",
                format!(
                    "Cannot directly construct {}, use createFromSkeleton method instead",
                    String::from_utf8_lossy(&class)
                ),
            ))
        }
        "format" => format_range(host, &call, &rf),
        "getErrorCode" => Ok(Value::Int(rf.err.borrow().code as i64)),
        "getErrorMessage" => Ok(Value::str(rf.err.borrow().message())),
        other => Err(common::not_implemented(CLASS, other)),
    }
}

/// `IntlNumberRangeFormatter::createFromSkeleton`.
fn create(host: &mut dyn Host, call: &Call) -> Result<Value, Thrown> {
    let skeleton = call.bytes(0);
    let given = call.bytes(1);
    let collapse = call.long(2, 0);
    let fallback = call.long(3, 0);
    error::error_reset();
    let max = sys::ULOC_FULLNAME_CAPACITY - 1;
    if given.len() > max {
        return Err(call.value_error(1, &format!("must be no longer than {max} characters")));
    }
    let locale = super::c_string(&if given.is_empty() {
        super::locale_get_default()
    } else {
        given
    });
    // SAFETY: a NUL-terminated locale; ICU returns a static string.
    if super::c_bytes(unsafe { sys::uloc_getISO3Language(locale.as_ptr()) }).is_empty() {
        return Err(call.value_error(
            1,
            &format!(
                "\"{}\" is invalid",
                String::from_utf8_lossy(locale.as_bytes())
            ),
        ));
    }
    let one_of = |names: [&str; 4], v: i64| names.iter().any(|n| class_int(CLASS, n) == v);
    if !one_of(
        [
            "COLLAPSE_AUTO",
            "COLLAPSE_NONE",
            "COLLAPSE_UNIT",
            "COLLAPSE_ALL",
        ],
        collapse,
    ) {
        return Err(call.value_error(
            2,
            "must be one of IntlNumberRangeFormatter::COLLAPSE_AUTO, \
             IntlNumberRangeFormatter::COLLAPSE_NONE, IntlNumberRangeFormatter::COLLAPSE_UNIT, or \
             IntlNumberRangeFormatter::COLLAPSE_ALL",
        ));
    }
    if !one_of(
        [
            "IDENTITY_FALLBACK_SINGLE_VALUE",
            "IDENTITY_FALLBACK_APPROXIMATELY_OR_SINGLE_VALUE",
            "IDENTITY_FALLBACK_APPROXIMATELY",
            "IDENTITY_FALLBACK_RANGE",
        ],
        fallback,
    ) {
        return Err(call.value_error(
            3,
            "must be one of IntlNumberRangeFormatter::IDENTITY_FALLBACK_SINGLE_VALUE, \
             IntlNumberRangeFormatter::IDENTITY_FALLBACK_APPROXIMATELY_OR_SINGLE_VALUE, \
             IntlNumberRangeFormatter::IDENTITY_FALLBACK_APPROXIMATELY, or \
             IntlNumberRangeFormatter::IDENTITY_FALLBACK_RANGE",
        ));
    }
    let mut status = sys::U_ZERO_ERROR;
    // SAFETY: the skeleton's bytes, a C locale, checked options.
    let f = unsafe {
        cpp::rhp_rangefmt_create(
            skeleton.as_ptr().cast(),
            skeleton.len() as i32,
            locale.as_ptr(),
            collapse as i32,
            fallback as i32,
            &mut status,
        )
    };
    if f.is_null() {
        // php overrides intl.error_level and intl.use_exceptions here.
        let msg = "Failed to create the number skeleton";
        error::in_ctor(|| error::set(host, &call.fname, status, msg))?;
        return Ok(Value::Null);
    }
    let owner = RangeFmtObj::default();
    owner.fmt.set(f as usize);
    let Some(obj) = host.instantiate(CLASS.as_bytes(), Vec::new()) else {
        return Ok(Value::Null);
    };
    let rf = common::state_of::<RangeFmtObj>(&obj).expect("an object");
    rf.fmt.set(owner.fmt.replace(0));
    Ok(obj)
}

fn number(v: Option<Value>) -> cpp::RangeNumber {
    match v {
        Some(Value::Float(d)) => cpp::RangeNumber {
            is_double: 1,
            d,
            i: 0,
        },
        v => cpp::RangeNumber {
            is_double: 0,
            d: 0.0,
            i: v.as_ref().map_or(0, rhp_values::conv::to_int),
        },
    }
}

/// `IntlNumberRangeFormatter::format`.
fn format_range(host: &mut dyn Host, call: &Call, rf: &RangeFmtObj) -> Result<Value, Thrown> {
    let (start, end) = (number(call.arg(0)), number(call.arg(1)));
    rf.err.borrow_mut().reset();
    error::error_reset();
    if rf.ptr().is_null() {
        // php asserts: nothing makes an object without a formatter.
        return Err(Thrown::error(
            "Error",
            "Found unconstructed IntlNumberRangeFormatter",
        ));
    }
    let (mut len, mut status) = (0, sys::U_ZERO_ERROR);
    // SAFETY: a live formatter and two numbers.
    let p = unsafe { cpp::rhp_rangefmt_format(rf.ptr(), &start, &end, &mut len, &mut status) };
    let mut fail = |status, msg: &str| -> Result<Value, Thrown> {
        error::in_ctor(|| error::errors_set(host, &rf.err, &call.fname, status, msg))?;
        Ok(Value::Null)
    };
    if sys::failure(status) {
        return fail(status, "Failed to format number range");
    }
    match super::utf16_to_utf8(&cpp::take_ustr(p, len).unwrap_or_default()) {
        Ok(s) => Ok(Value::str(s)),
        Err(st) => fail(st, "Failed to convert result to UTF-8"),
    }
}
