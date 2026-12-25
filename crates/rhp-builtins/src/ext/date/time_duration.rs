//! php-src's ext/date/php_time.c and time_duration.c: `Time\Duration`'s
//! native state, handlers and methods, over timelib's durations. The
//! prelude declares the class and `Time\TimeException`; every method body
//! is one `__time_duration($method, ...)` call into [`fn_time_duration`],
//! which parses the parameters itself (php's zpp).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_csrc::timelib::{self, sys, Duration};
use rhp_values::ops::deref;
use rhp_values::{ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};

use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

const CLASS: &str = "Time\\Duration";
const NANOS_IN_SEC: u64 = 1_000_000_000;
const NANOS_IN_MICRO: u64 = 1000;
const MICROS_IN_SEC: u64 = 1_000_000;
const NANOS_IN_MILLI: u64 = 1_000_000;
const MILLIS_IN_SEC: u64 = 1000;

/// `php_date_time_duration`: the duration, 0 until it is set.
#[derive(Default)]
struct DurationObj(Cell<Duration>);

thread_local! {
    /// `DATEG(duration_cache)`: the last object [`create_duration`] made.
    /// An equal duration asked for next is the same object.
    static CACHE: RefCell<Option<ObjectHandle>> = const { RefCell::new(None) };
}

/// RSHUTDOWN's part: release the cached duration.
pub(super) fn reset_state() {
    let old = CACHE.with(|c| c.borrow_mut().take());
    drop(old);
}

static HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::Custom(object_clone),
    compare: Some(object_compare),
    ..ObjectHandlers::STD
};

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: CLASS,
    handlers: &HANDLERS,
    create_object: true,
}];

/// `Z_DATE_TIME_DURATION_P(zv)->duration`.
fn duration_of(h: &ObjectHandle) -> Duration {
    object_handlers::payload_of::<DurationObj>(h).map_or_else(Duration::default, |d| d.0.get())
}

fn set_duration(h: &ObjectHandle, d: Duration) {
    object_handlers::set_payload(h, Rc::new(DurationObj(Cell::new(d))));
}

/// `time_duration_object_clone`.
fn object_clone(_: &mut dyn Host, src: &ObjectHandle, dst: &ObjectHandle) -> Result<(), Thrown> {
    set_duration(dst, duration_of(src));
    Ok(())
}

/// `time_duration_object_compare`.
fn object_compare(host: &mut dyn Host, a: &Value, b: &Value) -> Result<Option<i32>, Thrown> {
    // ZEND_COMPARE_OBJECTS_FALLBACK
    Ok(match (duration_object(host, a), duration_object(host, b)) {
        (Some(a), Some(b)) => Some(duration_of(&a).compare(&duration_of(&b))),
        _ => None,
    })
}

/// `v` as an object of the (final) class.
fn duration_object(host: &dyn Host, v: &Value) -> Option<ObjectHandle> {
    object_handlers::has_handlers(host, v, &HANDLERS)
        .then(|| object_handlers::object_of(v))
        .flatten()
}

// --- parameters ---------------------------------------------------------------

/// `Z_PARAM_ULONG`.
fn ulong_param(
    host: &mut dyn Host,
    args: &[Value],
    i: usize,
    method: &str,
    name: &str,
) -> Result<u64, Thrown> {
    let f = format!("{CLASS}::{method}");
    let n = zpp::long_arg(host, args, i, &f, name)?;
    u64::try_from(n)
        .map_err(|_| zpp::value_error(&f, i + 1, name, "must be greater than or equal to 0"))
}

/// `Z_PARAM_DATE_TIME_DURATION`.
fn duration_param(
    host: &dyn Host,
    args: &[Value],
    i: usize,
    method: &str,
    name: &str,
) -> Result<Duration, Thrown> {
    let v = args.get(i).map(deref).unwrap_or(Value::Null);
    match duration_object(host, &v) {
        Some(h) => Ok(duration_of(&h)),
        None => Err(Thrown::type_error(format!(
            "{CLASS}::{method}(): Argument #{} (${name}) must be of type {CLASS}, {} given",
            i + 1,
            zpp::zval_value_name(host, &v)
        ))),
    }
}

// --- errors -------------------------------------------------------------------

fn time_exception(msg: impl Into<String>) -> Thrown {
    Thrown::error("Time\\TimeException", msg.into())
}

/// `throw_out_of_range_exception`.
fn out_of_range() -> Thrown {
    time_exception("The maximum representable range is 9_223_372_035 seconds (roughly 292 years)")
}

/// `throw_timelib_error`.
fn timelib_error(error: i32) -> Thrown {
    let msg = String::from_utf8_lossy(timelib::error_message(error));
    match error {
        sys::TIMELIB_ERROR_SECONDS_OUT_OF_RANGE => out_of_range(),
        sys::TIMELIB_ERROR_DIVISION_BY_ZERO => {
            Thrown::error("DivisionByZeroError", "Division by zero")
        }
        sys::TIMELIB_ERROR_ISO8601_DURATION_PARSE_FAILURE
        | sys::TIMELIB_ERROR_DURATION_MISSING_PERIOD
        | sys::TIMELIB_ERROR_DURATION_ONLY_PERIOD_ALLOWED
        | sys::TIMELIB_ERROR_DURATION_DAYS_FOUND => time_exception(msg),
        _ => time_exception(format!("Failed to create a {CLASS}: {msg}")),
    }
}

// --- objects ------------------------------------------------------------------

/// `duration_representable`.
fn representable(d: &Duration) -> bool {
    d.seconds() <= 9_223_372_035
}

/// `create_duration_shell`, then the calculated duration (or timelib's
/// error) and `sync_properties`.
fn new_duration(host: &mut dyn Host, d: Result<Duration, i32>) -> Result<ObjectHandle, Thrown> {
    let h = super::objects::instantiate(host, CLASS.as_bytes())?;
    let error = match d {
        Ok(d) if !representable(&d) => out_of_range(),
        Ok(d) => {
            set_duration(&h, d);
            for (name, v) in PROPS.into_iter().zip([
                Value::Int(d.seconds() as i64),
                Value::Int(d.nanoseconds() as i64),
                Value::Bool(d.negative()),
            ]) {
                host.prop_store(&h, &PhpStr::from(name), Some(v));
            }
            return Ok(h);
        }
        Err(e) => timelib_error(e),
    };
    // The exception's object is made while the shell still has its handle.
    host.set_pending_throw(error);
    Err(host.take_pending_throw().unwrap_or_else(out_of_range))
}

/// `create_duration`: a positive duration, the cached object when it is the
/// one made last.
fn create_duration(host: &mut dyn Host, seconds: u64, nanoseconds: u64) -> Result<Value, Thrown> {
    let cached = CACHE.with(|c| c.borrow().clone()).filter(|h| {
        let d = duration_of(h);
        d.seconds() == seconds && u64::from(d.nanoseconds()) == nanoseconds
    });
    if let Some(h) = cached {
        return Ok(Value::Object(h));
    }
    let h = new_duration(host, Duration::new(seconds, nanoseconds as u32, false))?;
    let old = CACHE.with(|c| c.replace(Some(h.clone())));
    drop(old);
    Ok(Value::Object(h))
}

// --- __unserialize --------------------------------------------------------------

const PROPS: [&str; 3] = ["seconds", "nanoseconds", "negative"];

/// `object_properties_load` for this class: three public readonly typed
/// properties and no dynamic ones.
fn properties_load(host: &mut dyn Host, h: &ObjectHandle, data: &PhpArray) -> Result<(), Thrown> {
    let dynamic = |name: &[u8]| {
        Thrown::error(
            "Error",
            format!(
                "Cannot create dynamic property {CLASS}::${}",
                rhp_values::text::lossless(super::c_str(name))
            ),
        )
    };
    for (k, v) in data.iter() {
        let key = match k {
            ArrayKey::Int(n) => return Err(dynamic(n.to_string().as_bytes())),
            ArrayKey::Str(s) => s,
        };
        // zend_unmangle_property_name_ex; a name it refuses keeps its
        // leading NUL, where the message below ends.
        let bytes = key.as_bytes();
        let (name, bad) = match bytes {
            [0] | [0, _] | [0, 0, ..] => (bytes, Some("Illegal member variable name")),
            [0, rest @ .., _] => match rest.iter().position(|&b| b == 0) {
                Some(p) => (&bytes[p + 2..], None),
                None => (bytes, Some("Corrupt member variable name")),
            },
            _ => (bytes, None),
        };
        if let Some(msg) = bad {
            host.emit_diagnostic(crate::E_NOTICE, &rhp_values::text::bytes(&msg))?;
        }
        let Some(prop) = PROPS.into_iter().find(|p| p.as_bytes() == name) else {
            return Err(dynamic(name));
        };
        if matches!(v, Value::Ref(_)) {
            return Err(Thrown::error(
                "Error",
                format!("Cannot indirectly modify readonly property {CLASS}::${prop}"),
            ));
        }
        let storage = PhpStr::from(prop);
        if h.borrow().props().contains_key(&storage) {
            return Err(Thrown::error(
                "Error",
                format!("Cannot modify readonly property {CLASS}::${prop}"),
            ));
        }
        let ty = if prop == "negative" { "bool" } else { "int" };
        if !matches!((v, ty), (Value::Int(_), "int") | (Value::Bool(_), "bool")) {
            return Err(Thrown::type_error(format!(
                "Cannot assign {} to property {CLASS}::${prop} of type {ty}",
                zpp::zval_value_name(host, v)
            )));
        }
        host.prop_store(h, &storage, Some(v.clone()));
    }
    Ok(())
}

/// `Time\Duration::__unserialize`.
fn unserialize(host: &mut dyn Host, h: &ObjectHandle, args: &[Value]) -> Result<(), Thrown> {
    let v = args.first().map(deref).unwrap_or(Value::Null);
    let Value::Array(data) = &v else {
        return Err(Thrown::type_error(format!(
            "{CLASS}::__unserialize(): Argument #1 ($data) must be of type array, {} given",
            zpp::zval_value_name(host, &v)
        )));
    };
    let invalid = Thrown::error(
        "Exception",
        format!("Invalid serialization data for {CLASS} object"),
    );
    if let Err(e) = properties_load(host, h, data) {
        return Err(host.chain_thrown(invalid, e));
    }
    let [seconds, nanoseconds, negative] =
        PROPS.map(|p| h.borrow().props().get(&PhpStr::from(p)).cloned());
    let (Some(Value::Int(seconds)), Some(Value::Int(nanoseconds)), Some(Value::Bool(negative))) =
        (seconds, nanoseconds, negative)
    else {
        return Err(invalid);
    };
    let (Ok(seconds), Ok(nanoseconds)) = (u64::try_from(seconds), u64::try_from(nanoseconds))
    else {
        return Err(invalid);
    };
    if nanoseconds >= NANOS_IN_SEC {
        return Err(invalid);
    }
    let d = match Duration::new(seconds, nanoseconds as u32, negative) {
        Ok(d) => d,
        Err(e) => return Err(host.chain_thrown(invalid, timelib_error(e))),
    };
    set_duration(h, d);
    if !representable(&d) {
        return Err(host.chain_thrown(invalid, out_of_range()));
    }
    if negative != d.negative() {
        return Err(invalid);
    }
    Ok(())
}

// --- methods --------------------------------------------------------------------

/// `__time_duration($method, ...)`: an instance method gets `$this` first.
pub(crate) fn fn_time_duration(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(Value::Str(method)) = args.first().map(deref) else {
        return Ok(Value::Null);
    };
    let args = &args[1..];
    match method.as_bytes() {
        b"fromSeconds" => {
            let m = "fromSeconds";
            let seconds = ulong_param(host, args, 0, m, "seconds")?;
            let nanoseconds = ulong_param(host, args, 1, m, "nanoseconds")?;
            if nanoseconds >= NANOS_IN_SEC {
                return Err(zpp::value_error(
                    &format!("{CLASS}::{m}"),
                    2,
                    "nanoseconds",
                    "must be less than 1_000_000_000",
                ));
            }
            return create_duration(host, seconds, nanoseconds);
        }
        b"fromNanoseconds" => {
            let n = ulong_param(host, args, 0, "fromNanoseconds", "nanoseconds")?;
            return create_duration(host, n / NANOS_IN_SEC, n % NANOS_IN_SEC);
        }
        b"fromMicroseconds" => {
            let n = ulong_param(host, args, 0, "fromMicroseconds", "microseconds")?;
            let nanos = (n % MICROS_IN_SEC) * NANOS_IN_MICRO;
            return create_duration(host, n / MICROS_IN_SEC, nanos);
        }
        b"fromMilliseconds" => {
            let n = ulong_param(host, args, 0, "fromMilliseconds", "milliseconds")?;
            let nanos = (n % MILLIS_IN_SEC) * NANOS_IN_MILLI;
            return create_duration(host, n / MILLIS_IN_SEC, nanos);
        }
        b"fromMinutes" => {
            let n = ulong_param(host, args, 0, "fromMinutes", "minutes")?;
            let seconds = n.checked_mul(60).ok_or_else(out_of_range)?;
            return create_duration(host, seconds, 0);
        }
        b"fromHours" => {
            let n = ulong_param(host, args, 0, "fromHours", "hours")?;
            let seconds = n.checked_mul(3600).ok_or_else(out_of_range)?;
            return create_duration(host, seconds, 0);
        }
        b"fromIso8601DurationString" => {
            let f = "Time\\Duration::fromIso8601DurationString";
            let spec = zpp::str_param(host, args, 0, f, "specification")?;
            let d = if spec.contains(&0) {
                Err(sys::TIMELIB_ERROR_ISO8601_DURATION_PARSE_FAILURE)
            } else {
                Duration::from_iso8601(&spec)
            };
            let d = d.map_err(timelib_error)?;
            return new_duration(host, Ok(d)).map(Value::Object);
        }
        b"compare" => {
            let a = duration_param(host, args, 0, "compare", "a")?;
            let b = duration_param(host, args, 1, "compare", "b")?;
            return Ok(Value::Int(a.compare(&b).into()));
        }
        _ => {}
    }
    let Some(Value::Object(this)) = args.first().map(deref) else {
        return Ok(Value::Null);
    };
    let args = &args[1..];
    let original = duration_of(&this);
    let new = match method.as_bytes() {
        b"__unserialize" => {
            unserialize(host, &this, args)?;
            return Ok(Value::Null);
        }
        b"absolute" => {
            if !original.negative() {
                return Ok(Value::Object(this));
            }
            return create_duration(host, original.seconds(), original.nanoseconds().into());
        }
        b"negate" => original.negate(),
        b"add" => original.add(&duration_param(host, args, 0, "add", "duration")?),
        b"sub" => original.sub(&duration_param(host, args, 0, "sub", "duration")?),
        b"multiplyBy" => original.mul(ulong_param(host, args, 0, "multiplyBy", "factor")?),
        _ => original.div(ulong_param(host, args, 0, "divideBy", "divisor")?),
    };
    new_duration(host, new).map(Value::Object)
}
