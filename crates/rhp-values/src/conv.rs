//! Pure PHP value conversions and numeric-string parsing.
//!
//! These are infallible, AST-free, and depend only on `Value` + `fmt`, so both
//! the VM (echo, operators, casts) and `rhp-builtins`
//! (`intval`/`strval`/`is_numeric`/…) can share them. Conversions that can raise
//! a `Throwable` (e.g. arithmetic on arrays) are operators, in [`crate::ops`].
//!
//! All rules verified against php 8.5.8 (see `docs/design/php-semantics.md`).

use crate::fmt;
use crate::{PhpStr, Value};

/// A PHP numeric: the result of interpreting a value/string as a number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn to_value(self) -> Value {
        match self {
            Num::Int(n) => Value::Int(n),
            Num::Float(f) => Value::Float(f),
        }
    }
    pub fn as_f64(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(f) => f,
        }
    }
}

const WS: &[u8] = b" \t\n\r\x0b\x0c";

fn is_ws(b: u8) -> bool {
    WS.contains(&b)
}

/// `(bool)` / truthiness.
pub fn to_bool(v: &Value) -> bool {
    match v {
        Value::Null | Value::Undef => false,
        Value::Bool(b) => *b,
        Value::Int(n) => *n != 0,
        Value::Float(f) => *f != 0.0, // NaN is truthy; -0.0 is falsy
        Value::Str(s) => {
            let b = s.as_bytes();
            !(b.is_empty() || b == b"0")
        }
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) | Value::Closure(_) | Value::Resource(_) => true,
        Value::Ref(r) => to_bool(&r.borrow()),
    }
}

/// `echo` / `.` / `(string)` / interpolation form (precision 14).
///
/// Object `__toString` is not handled here (no interpreter access); objects are
/// a phase-7 concern and render as a placeholder until then.
pub fn to_string_bytes(v: &Value) -> Vec<u8> {
    match v {
        Value::Null | Value::Undef => Vec::new(),
        Value::Bool(true) => b"1".to_vec(),
        Value::Bool(false) => Vec::new(),
        Value::Int(n) => n.to_string().into_bytes(),
        Value::Float(f) => fmt::float_echo(*f),
        Value::Str(s) => s.as_bytes().to_vec(),
        Value::Array(_) => b"Array".to_vec(), // PHP also emits an E_WARNING
        Value::Object(_) => b"Object".to_vec(),
        // Closure→string is a fatal error in PHP; the VM intercepts it before
        // reaching this infallible path, so this placeholder is only a fallback.
        Value::Closure(_) => b"Closure".to_vec(),
        Value::Resource(r) => format!("Resource id #{}", r.id).into_bytes(),
        Value::Ref(r) => to_string_bytes(&r.borrow()),
    }
}

/// [`to_string_bytes`], borrowing a string's bytes instead of copying them
/// (a builtin's `string` argument after zpp).
#[inline]
pub fn str_bytes(v: &Value) -> std::borrow::Cow<'_, [u8]> {
    match v {
        Value::Str(s) => std::borrow::Cow::Borrowed(s.as_bytes()),
        v => std::borrow::Cow::Owned(to_string_bytes(v)),
    }
}

/// [`to_string_bytes`] as a php string: a string (also behind a reference)
/// is shared, not copied, like `zval_get_string()`. The handle keeps the
/// bytes alive and unchanged while user code runs, whatever becomes of `v`.
#[inline]
pub fn to_str(v: &Value) -> PhpStr {
    match v {
        Value::Str(s) => s.clone(),
        Value::Int(n) => int_str(*n),
        Value::Ref(r) => to_str(&r.borrow()),
        v => PhpStr::from_vec(to_string_bytes(v)),
    }
}

/// An int's decimal digits, written into `buf` (no heap buffer).
#[inline]
pub fn int_digits(n: i64, buf: &mut [u8; 20]) -> &[u8] {
    let mut i = buf.len();
    let mut u = n.unsigned_abs();
    loop {
        i -= 1;
        buf[i] = b'0' + (u % 10) as u8;
        u /= 10;
        if u == 0 {
            break;
        }
    }
    if n < 0 {
        // i64::MIN has 19 digits, so there is room for the sign.
        i -= 1;
        buf[i] = b'-';
    }
    &buf[i..]
}

/// An int's decimal string.
pub fn int_str(n: i64) -> PhpStr {
    PhpStr::from_slice(int_digits(n, &mut [0; 20]))
}

/// `(int)` cast.
pub fn to_int(v: &Value) -> i64 {
    match v {
        Value::Null | Value::Undef => 0,
        Value::Bool(b) => *b as i64,
        Value::Int(n) => *n,
        Value::Float(f) => crate::float_to_int(*f),
        Value::Str(s) => match scan_number(s.as_bytes()) {
            Some((Num::Int(n), _)) => n,
            Some((Num::Float(f), _)) => float_to_int_cap(f),
            None => 0,
        },
        Value::Array(a) => !a.is_empty() as i64,
        Value::Object(_) | Value::Closure(_) => 1,
        Value::Resource(r) => r.id as i64,
        Value::Ref(r) => to_int(&r.borrow()),
    }
}

/// `zend_dval_to_lval_cap`: a float string saturates (as strtol did).
pub fn float_to_int_cap(f: f64) -> i64 {
    if !f.is_finite() {
        0
    } else if f >= 9_223_372_036_854_775_808.0 {
        i64::MAX
    } else if f < -9_223_372_036_854_775_808.0 {
        i64::MIN
    } else {
        f as i64
    }
}

/// `(float)` cast.
pub fn to_float(v: &Value) -> f64 {
    match v {
        Value::Null | Value::Undef => 0.0,
        Value::Bool(b) => *b as i64 as f64,
        Value::Int(n) => *n as f64,
        Value::Float(f) => *f,
        // zend_strtod: "-0" is -0.0.
        Value::Str(s) => match scan_number(s.as_bytes()) {
            Some((Num::Int(0), _)) if s.as_bytes().iter().find(|&&b| !is_ws(b)) == Some(&b'-') => {
                -0.0
            }
            Some((num, _)) => num.as_f64(),
            None => 0.0,
        },
        Value::Array(a) => !a.is_empty() as i64 as f64,
        Value::Object(_) | Value::Closure(_) => 1.0,
        Value::Resource(r) => r.id as f64,
        Value::Ref(r) => to_float(&r.borrow()),
    }
}

/// Interpret a scalar as a number for arithmetic. Strings use their leading
/// numeric prefix (PHP's "non well formed numeric string" behavior). Arrays and
/// objects are rejected by the caller before this is reached.
///
/// Returns `(num, well_formed)`: `well_formed` is false when a string had
/// trailing non-numeric bytes (PHP would emit a warning) or was non-numeric.
pub fn to_number(v: &Value) -> (Num, bool) {
    match v {
        Value::Null | Value::Undef => (Num::Int(0), true),
        Value::Bool(b) => (Num::Int(*b as i64), true),
        Value::Int(n) => (Num::Int(*n), true),
        Value::Float(f) => (Num::Float(*f), true),
        Value::Str(s) => {
            let bytes = s.as_bytes();
            match scan_number(bytes) {
                Some((num, end)) => (num, bytes[end..].iter().all(|&b| is_ws(b))),
                None => (Num::Int(0), false),
            }
        }
        Value::Ref(r) => to_number(&r.borrow()),
        Value::Resource(r) => (Num::Int(r.id as i64), true),
        Value::Array(_) | Value::Object(_) | Value::Closure(_) => (Num::Int(0), false),
    }
}

/// Strict numeric-string test (`is_numeric`): the whole string, after trimming
/// surrounding whitespace, is a valid int or float. Leading AND trailing
/// whitespace are allowed (PHP 8). Hex/binary/octal prefixes are NOT numeric.
pub fn numeric_string(s: &[u8]) -> Option<Num> {
    let (num, end) = scan_number(s)?;
    if s[end..].iter().all(|&b| is_ws(b)) {
        Some(num)
    } else {
        None
    }
}

/// Does this value count as numeric for `is_numeric()`? (int/float always;
/// strings per [`numeric_string`]; everything else no.)
pub fn is_numeric(v: &Value) -> bool {
    match v {
        Value::Int(_) | Value::Float(_) => true,
        Value::Str(s) => numeric_string(s.as_bytes()).is_some(),
        Value::Ref(r) => is_numeric(&r.borrow()),
        _ => false,
    }
}

/// Scan a leading number from `s` (after skipping leading ASCII whitespace).
/// Returns the parsed [`Num`] and the byte index immediately after the number
/// (so the caller can check for trailing garbage). `None` if no number is found.
///
/// Integer forms that overflow `i64` become `Num::Float`, matching PHP.
pub fn scan_number(s: &[u8]) -> Option<(Num, usize)> {
    let mut i = 0;
    while i < s.len() && is_ws(s[i]) {
        i += 1;
    }
    let num_start = i;

    // optional sign
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }

    let int_digits_start = i;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    let has_int_digits = i > int_digits_start;

    let mut is_float = false;
    // fractional part
    if i < s.len() && s[i] == b'.' {
        is_float = true;
        i += 1;
        let frac_start = i;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
        let has_frac_digits = i > frac_start;
        if !has_int_digits && !has_frac_digits {
            // lone "." (or "-.") — not a number
            return None;
        }
    } else if !has_int_digits {
        return None;
    }

    // exponent (only if followed by valid digits)
    if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
        let mut j = i + 1;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            j += 1;
        }
        let exp_digits_start = j;
        while j < s.len() && s[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_digits_start {
            is_float = true;
            i = j;
        }
        // else: the 'e' is not part of the number; stop before it.
    }

    let text = std::str::from_utf8(&s[num_start..i]).ok()?;
    if is_float {
        let f: f64 = text.parse().ok()?;
        Some((Num::Float(f), i))
    } else {
        match text.parse::<i64>() {
            Ok(n) => Some((Num::Int(n), i)),
            // integer literal too large for i64 => float (as PHP does)
            Err(_) => {
                let f: f64 = text.parse().ok()?;
                Some((Num::Float(f), i))
            }
        }
    }
}

#[cfg(test)]
mod tests;
