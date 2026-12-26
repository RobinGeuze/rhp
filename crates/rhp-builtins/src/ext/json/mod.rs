//! JSON builtins: `json_encode`, `json_decode`, `json_last_error`,
//! `json_last_error_msg`, and the `JSON_*` constants.
//!
//! Every behaviour is verified byte-for-byte against the local php binary
//! (see `json/tests.rs` — expected values are hardcoded from `php -r`).
//!
//! ## Scope / known gaps
//! - `json_decode` decodes JSON objects to a `stdClass` (default / `$associative
//!   == false`) via `Host::make_object`, or to an associative array when
//!   `$associative` is true (or `JSON_OBJECT_AS_ARRAY`). The intentional
//!   divergence from php; everything else (numbers, unicode escapes incl.
//!   surrogate pairs, depth limit, duplicate keys = last wins, trailing data =
//!   error, `json_last_error`) matches php.
//! - `JSON_THROW_ON_ERROR` throws a `JsonException`-named error, but cannot set
//!   `getCode()` (engine errors carry no code), and catching it requires the
//!   `JsonException` class to be registered by the host.

use std::cell::Cell;

use rhp_values::ops::deref;
use rhp_values::{conv, fmt, ArrayKey, PhpArray, PhpStr, Value};

use crate::{Host, Thrown};

thread_local! {
    /// The JsonSerializable objects whose jsonSerialize() is running.
    static SERIALIZING: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

// --- json_last_error state --------------------------------------------------

// Error codes (php `JSON_ERROR_*`).
const JSON_ERROR_NONE: i64 = 0;
const JSON_ERROR_DEPTH: i64 = 1;
const JSON_ERROR_STATE_MISMATCH: i64 = 2;
const JSON_ERROR_CTRL_CHAR: i64 = 3;
const JSON_ERROR_SYNTAX: i64 = 4;
const JSON_ERROR_UTF8: i64 = 5;
const JSON_ERROR_RECURSION: i64 = 6;
const JSON_ERROR_INF_OR_NAN: i64 = 7;
const JSON_ERROR_UNSUPPORTED_TYPE: i64 = 8;
const JSON_ERROR_INVALID_PROPERTY_NAME: i64 = 9;
const JSON_ERROR_UTF16: i64 = 10;
const JSON_ERROR_NON_BACKED_ENUM: i64 = 11;

// Encode flags.
const JSON_HEX_TAG: i64 = 1;
const JSON_HEX_AMP: i64 = 2;
const JSON_HEX_APOS: i64 = 4;
const JSON_HEX_QUOT: i64 = 8;
const JSON_FORCE_OBJECT: i64 = 16;
const JSON_NUMERIC_CHECK: i64 = 32;
const JSON_UNESCAPED_SLASHES: i64 = 64;
const JSON_PRETTY_PRINT: i64 = 128;
const JSON_UNESCAPED_UNICODE: i64 = 256;
const JSON_PARTIAL_OUTPUT_ON_ERROR: i64 = 512;
const JSON_PRESERVE_ZERO_FRACTION: i64 = 1024;
const JSON_UNESCAPED_LINE_TERMINATORS: i64 = 2048;
const JSON_INVALID_UTF8_IGNORE: i64 = 1_048_576;
const JSON_INVALID_UTF8_SUBSTITUTE: i64 = 2_097_152;
const JSON_THROW_ON_ERROR: i64 = 4_194_304;

// Decode flags.
const JSON_OBJECT_AS_ARRAY: i64 = 1;
const JSON_BIGINT_AS_STRING: i64 = 2;

/// `php_json_error_details`: the code, and where the decoder's failing token
/// starts (both 0 without a location).
#[derive(Clone, Copy)]
struct ErrorDetails {
    code: i64,
    line: usize,
    column: usize,
}

impl ErrorDetails {
    const fn new(code: i64) -> Self {
        ErrorDetails {
            code,
            line: 0,
            column: 0,
        }
    }

    /// The error `code` at the token that starts at `s[token]`:
    /// `php_json_parser_error_details`. Only NL ends a line, and a column is
    /// a UTF-8 character (every byte that is no continuation byte).
    fn at(code: i64, s: &[u8], token: usize) -> Self {
        let before = &s[..token];
        let line_start = (before.iter().rposition(|&b| b == b'\n')).map_or(0, |i| i + 1);
        ErrorDetails {
            code,
            line: 1 + before.iter().filter(|&&b| b == b'\n').count(),
            column: 1
                + (before[line_start..].iter())
                    .filter(|&&b| b & 0xc0 != 0x80)
                    .count(),
        }
    }

    /// `php_json_get_error_msg_with_location`.
    fn message(&self) -> String {
        let msg = error_msg(self.code);
        if self.line > 0 && self.column > 0 {
            return format!("{msg} near location {}:{}", self.line, self.column);
        }
        msg.to_string()
    }
}

thread_local! {
    static LAST_ERROR: Cell<ErrorDetails> = const { Cell::new(ErrorDetails::new(JSON_ERROR_NONE)) };
}

pub(crate) fn reset_state() {
    set_last_error(ErrorDetails::new(JSON_ERROR_NONE));
}

fn set_last_error(details: ErrorDetails) {
    LAST_ERROR.with(|c| c.set(details));
}

fn get_last_error() -> ErrorDetails {
    LAST_ERROR.with(|c| c.get())
}

/// `php_json_get_error_msg`: the text for an error code, without a location.
fn error_msg(code: i64) -> &'static str {
    match code {
        JSON_ERROR_NONE => "No error",
        JSON_ERROR_DEPTH => "Maximum stack depth exceeded",
        JSON_ERROR_STATE_MISMATCH => "State mismatch (invalid or malformed JSON)",
        JSON_ERROR_CTRL_CHAR => "Control character error, possibly incorrectly encoded",
        JSON_ERROR_SYNTAX => "Syntax error",
        JSON_ERROR_UTF8 => "Malformed UTF-8 characters, possibly incorrectly encoded",
        JSON_ERROR_RECURSION => "Recursion detected",
        JSON_ERROR_INF_OR_NAN => "Inf and NaN cannot be JSON encoded",
        JSON_ERROR_UNSUPPORTED_TYPE => "Type is not supported",
        JSON_ERROR_INVALID_PROPERTY_NAME => "The decoded property name is invalid",
        JSON_ERROR_UTF16 => "Single unpaired UTF-16 surrogate in unicode escape",
        JSON_ERROR_NON_BACKED_ENUM => "Non-backed enums have no default serialization",
        _ => "Unknown error",
    }
}

// ---------------------------------------------------------------------------
// json_encode
// ---------------------------------------------------------------------------

fn fn_json_encode(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let flags = args.get(1).map(|v| conv::to_int(&deref(v))).unwrap_or(0);
    let max_depth = args.get(2).map_or(512, |v| conv::to_int(&deref(v)));
    let Ok(max_depth) = i32::try_from(max_depth) else {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "json_encode(): Argument #3 ($depth) must be between {} and {}",
                i32::MIN,
                i32::MAX
            ),
        ));
    };
    let mut out = Vec::new();
    let mut enc = Encoder {
        flags,
        arrays: Vec::new(),
        objects: Vec::new(),
        depth: 0,
        max_depth,
        error_code: JSON_ERROR_NONE,
    };
    let r = enc.value(host, &deref(&args[0]), &mut out, 0);
    // php sets json_last_error() from the encoder's own code, except when
    // it throws instead (JSON_THROW_ON_ERROR without PARTIAL_OUTPUT).
    let code = enc.error_code;
    let partial = flags & JSON_PARTIAL_OUTPUT_ON_ERROR != 0;
    if flags & JSON_THROW_ON_ERROR == 0 || partial {
        set_last_error(ErrorDetails::new(code));
        // an exception from jsonSerialize() propagates
        r?;
        if code != JSON_ERROR_NONE && !partial {
            return Ok(Value::Bool(false));
        }
    } else {
        r?;
        if code != JSON_ERROR_NONE {
            return Err(json_exception(host, ErrorDetails::new(code)));
        }
    }
    Ok(Value::str(out))
}

fn indent(out: &mut Vec<u8>, level: usize) {
    for _ in 0..level {
        out.extend_from_slice(b"    ");
    }
}

/// php's `php_json_encoder`: the flags, the containers being encoded
/// (recursion protection) and the nesting depth against `$depth`.
struct Encoder {
    flags: i64,
    arrays: Vec<usize>,
    objects: Vec<u32>,
    depth: i32,
    max_depth: i32,
    /// php's `encoder->error_code`: the last failure.
    error_code: i64,
}

impl Encoder {
    /// Close one array or object level: php checks the depth after its
    /// elements, so an empty container counts too.
    fn leave_level(&mut self) -> bool {
        if self.depth > self.max_depth {
            self.error_code = JSON_ERROR_DEPTH;
            if self.flags & JSON_PARTIAL_OUTPUT_ON_ERROR == 0 {
                return false;
            }
        }
        self.depth -= 1;
        true
    }

    /// A string value; under JSON_PARTIAL_OUTPUT_ON_ERROR a bad one is `null`.
    fn string(&mut self, s: &[u8], out: &mut Vec<u8>) -> bool {
        if encode_string(s, out, self.flags) {
            return true;
        }
        self.error_code = JSON_ERROR_UTF8;
        self.flags & JSON_PARTIAL_OUTPUT_ON_ERROR != 0
    }

    /// A key: a bad one is `""` under JSON_PARTIAL_OUTPUT_ON_ERROR, else it
    /// fails the call.
    fn key(&mut self, s: &[u8], out: &mut Vec<u8>) -> bool {
        if !encode_string(s, out, self.flags) {
            self.error_code = JSON_ERROR_UTF8;
            if self.flags & JSON_PARTIAL_OUTPUT_ON_ERROR == 0 {
                return false;
            }
            out.truncate(out.len() - 4);
            out.extend_from_slice(b"\"\"");
        }
        true
    }

    /// A failure `code`: with JSON_PARTIAL_OUTPUT_ON_ERROR, `subst` is written
    /// in place of the value and encoding continues.
    fn fail(&mut self, code: i64, out: &mut Vec<u8>, subst: &[u8]) -> bool {
        self.error_code = code;
        if self.flags & JSON_PARTIAL_OUTPUT_ON_ERROR != 0 {
            out.extend_from_slice(subst);
            true
        } else {
            false
        }
    }

    /// Encode one value. `Ok(false)` on an unencodable value (invalid
    /// UTF-8, recursion, …) — php then fails the whole call.
    fn value(
        &mut self,
        host: &mut dyn Host,
        v: &Value,
        out: &mut Vec<u8>,
        level: usize,
    ) -> Result<bool, Thrown> {
        let flags = self.flags;
        let pretty = flags & JSON_PRETTY_PRINT != 0;
        // php_json_encode_array's stack check.
        if matches!(v, Value::Array(_) | Value::Object(_)) && crate::zend::call_stack::overflowed()
        {
            return Ok(self.fail(JSON_ERROR_DEPTH, out, b"null"));
        }
        match v {
            Value::Null | Value::Undef => out.extend_from_slice(b"null"),
            Value::Bool(true) => out.extend_from_slice(b"true"),
            Value::Bool(false) => out.extend_from_slice(b"false"),
            Value::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
            Value::Float(f) => {
                if f.is_finite() {
                    encode_float(*f, out, flags);
                } else {
                    // Not a failure yet: encoding goes on, and a later error
                    // replaces this one.
                    self.error_code = JSON_ERROR_INF_OR_NAN;
                    out.push(b'0');
                }
            }
            Value::Str(s) => {
                if flags & JSON_NUMERIC_CHECK != 0 {
                    if let Some(num) = conv::numeric_string(s.as_bytes()) {
                        match num {
                            conv::Num::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
                            conv::Num::Float(f) if f.is_finite() => encode_float(f, out, flags),
                            conv::Num::Float(_) => return Ok(self.string(s.as_bytes(), out)),
                        }
                        return Ok(true);
                    }
                }
                return Ok(self.string(s.as_bytes(), out));
            }
            Value::Array(a) => {
                let id = a.data_ptr();
                if self.arrays.contains(&id) {
                    return Ok(self.fail(JSON_ERROR_RECURSION, out, b"null"));
                }
                self.arrays.push(id);
                let r = self.array(host, a, out, level, pretty);
                self.arrays.pop();
                return r;
            }
            Value::Object(h) => return self.object(host, h, out, level, pretty),
            Value::Closure(_) => {
                // A Closure encodes as an empty object in php.
                return self.props(host, &[], out, level, pretty);
            }
            Value::Resource(_) => {
                return Ok(self.fail(JSON_ERROR_UNSUPPORTED_TYPE, out, b"null"));
            }
            Value::Ref(r) => {
                let inner = r.borrow().clone();
                return self.value(host, &inner, out, level);
            }
        }
        Ok(true)
    }

    /// An object: `JsonSerializable::jsonSerialize()`'s result, a backed
    /// enum's value, else a JSON object of its public properties (php skips
    /// every mangled — protected / private — name regardless of scope).
    fn object(
        &mut self,
        host: &mut dyn Host,
        h: &rhp_values::ObjectHandle,
        out: &mut Vec<u8>,
        level: usize,
        pretty: bool,
    ) -> Result<bool, Thrown> {
        let (class_id, id) = {
            let b = h.borrow();
            (b.class, b.id)
        };
        let cname = host.class_name(class_id).unwrap_or_default();
        if host.reflect_is_a(&cname, b"JsonSerializable") {
            // php's JSON guard is on the object: a json_encode() that
            // jsonSerialize() runs sees it too.
            if self.objects.contains(&id) || SERIALIZING.with(|g| g.borrow().contains(&id)) {
                return Ok(self.fail(JSON_ERROR_RECURSION, out, b"null"));
            }
            self.objects.push(id);
            let mut cb = PhpArray::new();
            cb.push(Value::Object(h.clone()));
            cb.push(Value::str("jsonSerialize"));
            SERIALIZING.with(|g| g.borrow_mut().push(id));
            let r = host.call_callable(&Value::Array(cb), &[]);
            SERIALIZING.with(|g| g.borrow_mut().pop());
            let r = match r {
                Ok(v) => deref(&v),
                Err(t) => {
                    self.objects.pop();
                    return Err(t);
                }
            };
            // `return $this;` encodes the object's properties directly.
            let same = matches!(&r, Value::Object(o) if o.borrow().id == id);
            let res = if same {
                self.objects.pop();
                self.plain_object(host, h, out, level, pretty)
            } else {
                let res = self.value(host, &r, out, level);
                self.objects.pop();
                res
            };
            // (zval_ptr_dtor(&retval): what only it held goes here.)
            let holds = |v: &Value| matches!(v, Value::Object(_) | Value::Closure(_));
            let frees = match &r {
                Value::Array(a) => a.values().any(holds),
                r => !same && holds(r),
            };
            drop(r);
            if frees {
                host.run_released_destructors()?;
            }
            return res;
        }
        if host.is_enum_class(class_id) {
            let value = h.borrow().props().get(&PhpStr::from("value")).cloned();
            return match value {
                Some(v) => self.value(host, &deref(&v), out, level),
                None => Ok(self.fail(JSON_ERROR_NON_BACKED_ENUM, out, b"0")),
            };
        }
        self.plain_object(host, h, out, level, pretty)
    }

    fn plain_object(
        &mut self,
        host: &mut dyn Host,
        h: &rhp_values::ObjectHandle,
        out: &mut Vec<u8>,
        level: usize,
        pretty: bool,
    ) -> Result<bool, Thrown> {
        let (class_id, id) = {
            let b = h.borrow();
            (b.class, b.id)
        };
        let guard = !host
            .object_handlers(class_id)
            .is_some_and(|t| t.properties_copied);
        if guard && self.objects.contains(&id) {
            return Ok(self.fail(JSON_ERROR_RECURSION, out, b"null"));
        }
        // get_properties_for(JSON): an internal class's view (an
        // ArrayObject's storage, always encoded as an object). As for any
        // object, mangled (protected and private) keys are skipped.
        let view = crate::zend::object_handlers::properties_for(
            host,
            h,
            crate::zend::object_handlers::PropPurpose::Json,
        )?;
        let props: Vec<(PhpStr, Value)> = match view {
            Some(a) => a
                .iter()
                .filter(|(k, _)| {
                    !matches!(k, rhp_values::ArrayKey::Str(s) if s.as_bytes().first() == Some(&0))
                })
                .map(|(k, v)| {
                    let k = match k {
                        rhp_values::ArrayKey::Int(n) => PhpStr::from(n.to_string().as_str()),
                        rhp_values::ArrayKey::Str(s) => s.clone(),
                    };
                    (k, deref(v))
                })
                .collect(),
            None => {
                let b = h.borrow();
                b.props()
                    .iter()
                    .filter(|(k, _)| {
                        host.mangled_prop_name(b.class, k).as_bytes().first() != Some(&0)
                            && !host.is_internal_slot(b.class, k)
                    })
                    .map(|(k, v)| (k.clone(), deref(v)))
                    .collect()
            }
        };
        self.objects.push(id);
        let r = self.props(host, &props, out, level, pretty);
        self.objects.pop();
        r
    }

    /// Encode an object's properties as a JSON object (`{"k":v,...}`, always braces).
    fn props(
        &mut self,
        host: &mut dyn Host,
        props: &[(PhpStr, Value)],
        out: &mut Vec<u8>,
        level: usize,
        pretty: bool,
    ) -> Result<bool, Thrown> {
        out.push(b'{');
        self.depth += 1;
        if props.is_empty() {
            if !self.leave_level() {
                return Ok(false);
            }
            out.push(b'}');
            return Ok(true);
        }
        for (i, (k, val)) in props.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            if pretty {
                out.push(b'\n');
                indent(out, level + 1);
            }
            if !self.key(k.as_bytes(), out) {
                return Ok(false);
            }
            out.extend_from_slice(if pretty { b": " } else { b":" });
            if !self.value(host, val, out, level + 1)? {
                return Ok(false);
            }
        }
        if !self.leave_level() {
            return Ok(false);
        }
        if pretty {
            out.push(b'\n');
            indent(out, level);
        }
        out.push(b'}');
        Ok(true)
    }

    fn array(
        &mut self,
        host: &mut dyn Host,
        a: &PhpArray,
        out: &mut Vec<u8>,
        level: usize,
        pretty: bool,
    ) -> Result<bool, Thrown> {
        let flags = self.flags;
        let force_object = flags & JSON_FORCE_OBJECT != 0;
        let is_list = !force_object
            && a.iter()
                .enumerate()
                .all(|(i, (k, _))| matches!(k, ArrayKey::Int(n) if n == i as i64));
        let (open, close) = if is_list { (b'[', b']') } else { (b'{', b'}') };
        out.push(open);
        self.depth += 1;
        if a.is_empty() {
            if !self.leave_level() {
                return Ok(false);
            }
            out.push(close);
            return Ok(true);
        }
        for (i, (k, val)) in a.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            if pretty {
                out.push(b'\n');
                indent(out, level + 1);
            }
            if !is_list {
                let ok = match k {
                    ArrayKey::Int(n) => self.key(n.to_string().as_bytes(), out),
                    ArrayKey::Str(s) => self.key(s.as_bytes(), out),
                };
                if !ok {
                    return Ok(false);
                }
                out.extend_from_slice(if pretty { b": " } else { b":" });
            }
            if !self.value(host, val, out, level + 1)? {
                return Ok(false);
            }
        }
        if !self.leave_level() {
            return Ok(false);
        }
        if pretty {
            out.push(b'\n');
            indent(out, level);
        }
        out.push(close);
        Ok(true)
    }
}

fn encode_float(f: f64, out: &mut Vec<u8>, flags: i64) {
    let mut s = fmt::float_serialize(f);
    // php's json uses a lowercase exponent ('1.0e+20'); float_serialize emits the
    // var_dump-style uppercase 'E'.
    for b in s.iter_mut() {
        if *b == b'E' {
            *b = b'e';
        }
    }
    // JSON_PRESERVE_ZERO_FRACTION: an integral value keeps a `.0`.
    if flags & JSON_PRESERVE_ZERO_FRACTION != 0
        && s.iter().all(|&b| b.is_ascii_digit() || b == b'-')
    {
        s.extend_from_slice(b".0");
    }
    out.extend_from_slice(&s);
}

/// Append a JSON string literal for `bytes`. Returns false on invalid UTF-8.
/// json_encoder.c `php_json_escape_string` (without the numeric check, which
/// the caller does). On invalid UTF-8 it drops what it wrote, writes `null`
/// under JSON_PARTIAL_OUTPUT_ON_ERROR, and returns false.
fn encode_string(s: &[u8], out: &mut Vec<u8>, flags: i64) -> bool {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    // The bytes that need more than a copy: controls, `"&'/<>\`, and >= 0x80.
    const CHARMAP: [u32; 8] = [
        0xffffffff, 0x500080c4, 0x10000000, 0x00000000, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ];
    fn u_escape(out: &mut Vec<u8>, us: u32) {
        out.extend_from_slice(&[
            b'\\',
            b'u',
            DIGITS[(us >> 12) as usize & 0xf],
            DIGITS[(us >> 8) as usize & 0xf],
            DIGITS[(us >> 4) as usize & 0xf],
            DIGITS[us as usize & 0xf],
        ]);
    }
    if s.is_empty() {
        out.extend_from_slice(b"\"\"");
        return true;
    }
    let checkpoint = out.len();
    out.reserve(s.len() + 2);
    out.push(b'"');
    let mut i = 0;
    while i < s.len() {
        // Copy the run of plain bytes in one go.
        let start = i;
        while i < s.len() && CHARMAP[(s[i] >> 5) as usize] & (1 << (s[i] & 31)) == 0 {
            i += 1;
        }
        out.extend_from_slice(&s[start..i]);
        if i == s.len() {
            break;
        }
        let us = s[i];
        if us >= 0x80 {
            let at = i;
            match crate::ext::standard::html::php_next_utf8_char(s, &mut i) {
                None if flags & JSON_INVALID_UTF8_IGNORE != 0 => {}
                None if flags & JSON_INVALID_UTF8_SUBSTITUTE != 0 => {
                    if flags & JSON_UNESCAPED_UNICODE != 0 {
                        out.extend_from_slice("\u{fffd}".as_bytes());
                    } else {
                        out.extend_from_slice(b"\\ufffd");
                    }
                }
                None => {
                    out.truncate(checkpoint);
                    if flags & JSON_PARTIAL_OUTPUT_ON_ERROR != 0 {
                        out.extend_from_slice(b"null");
                    }
                    return false;
                }
                // U+2028/U+2029 stay escaped unless JSON_UNESCAPED_LINE_TERMINATORS.
                Some(cp)
                    if flags & JSON_UNESCAPED_UNICODE != 0
                        && (flags & JSON_UNESCAPED_LINE_TERMINATORS != 0
                            || !(0x2028..=0x2029).contains(&cp)) =>
                {
                    out.extend_from_slice(&s[at..i]);
                }
                Some(cp) if cp >= 0x10000 => {
                    let v = cp - 0x10000;
                    u_escape(out, 0xd800 | (v >> 10));
                    u_escape(out, 0xdc00 | (v & 0x3ff));
                }
                Some(cp) => u_escape(out, cp),
            }
            continue;
        }
        i += 1;
        match us {
            b'"' if flags & JSON_HEX_QUOT != 0 => out.extend_from_slice(b"\\u0022"),
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'/' if flags & JSON_UNESCAPED_SLASHES != 0 => out.push(b'/'),
            b'/' => out.extend_from_slice(b"\\/"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0c => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            b'<' if flags & JSON_HEX_TAG != 0 => out.extend_from_slice(b"\\u003C"),
            b'>' if flags & JSON_HEX_TAG != 0 => out.extend_from_slice(b"\\u003E"),
            b'&' if flags & JSON_HEX_AMP != 0 => out.extend_from_slice(b"\\u0026"),
            b'\'' if flags & JSON_HEX_APOS != 0 => out.extend_from_slice(b"\\u0027"),
            b'<' | b'>' | b'&' | b'\'' => out.push(us),
            _ => u_escape(out, us as u32),
        }
    }
    out.push(b'"');
    true
}

// ---------------------------------------------------------------------------
// json_decode
// ---------------------------------------------------------------------------

fn fn_json_decode(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let json = conv::to_string_bytes(&deref(&args[0]));
    // $associative: null (default) -> objects as stdClass (we fall back to array);
    // true -> array; false -> stdClass (-> array fallback). JSON_OBJECT_AS_ARRAY
    // also forces array.
    let assoc_arg = args.get(1).map(deref);
    let flags = args.get(3).map(|v| conv::to_int(&deref(v))).unwrap_or(0);
    let assoc = match assoc_arg {
        None | Some(Value::Null) => flags & JSON_OBJECT_AS_ARRAY != 0,
        Some(v) => conv::to_bool(&v),
    };
    let max_depth = args.get(2).map(|v| conv::to_int(&deref(v))).unwrap_or(512);
    let bigint_as_string = flags & JSON_BIGINT_AS_STRING != 0;
    // php leaves json_last_error() alone when it throws instead.
    let throw = flags & JSON_THROW_ON_ERROR != 0;
    let fail = |host: &mut dyn Host, details: ErrorDetails| {
        if throw {
            return Err(json_exception(host, details));
        }
        set_last_error(details);
        Ok(Value::Null)
    };
    if !throw {
        set_last_error(ErrorDetails::new(JSON_ERROR_NONE));
    }
    if json.is_empty() {
        return fail(host, ErrorDetails::new(JSON_ERROR_SYNTAX));
    }
    if max_depth <= 0 {
        return Err(Thrown::error(
            "ValueError",
            "json_decode(): Argument #3 ($depth) must be greater than 0",
        ));
    }
    if max_depth > i32::MAX as i64 {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "json_decode(): Argument #3 ($depth) must be less than or equal to {}",
                i32::MAX
            ),
        ));
    }

    let mut p = Parser {
        s: &json,
        i: 0,
        below: 0,
        token: 0,
        max_depth,
        assoc,
        bigint_as_string,
        invalid_utf8: flags & (JSON_INVALID_UTF8_IGNORE | JSON_INVALID_UTF8_SUBSTITUTE),
        host,
    };
    match p.parse() {
        Ok(v) => Ok(v),
        Err(details) => fail(p.host, details),
    }
}

/// `json_validate(string $json, int $depth = 512, int $flags = 0)`.
fn fn_json_validate(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let json = conv::to_string_bytes(&deref(&args[0]));
    let depth = args.get(1).map(|v| conv::to_int(&deref(v))).unwrap_or(512);
    let flags = args.get(2).map(|v| conv::to_int(&deref(v))).unwrap_or(0);
    if flags != 0 && flags != JSON_INVALID_UTF8_IGNORE {
        return Err(Thrown::error(
            "ValueError",
            "json_validate(): Argument #3 ($flags) must be a valid flag (allowed flags: JSON_INVALID_UTF8_IGNORE)",
        ));
    }
    if json.is_empty() {
        set_last_error(ErrorDetails::new(JSON_ERROR_SYNTAX));
        return Ok(Value::Bool(false));
    }
    set_last_error(ErrorDetails::new(JSON_ERROR_NONE));
    if depth <= 0 {
        return Err(Thrown::error(
            "ValueError",
            "json_validate(): Argument #2 ($depth) must be greater than 0",
        ));
    }
    if depth > i32::MAX as i64 {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "json_validate(): Argument #2 ($depth) must be less than or equal to {}",
                i32::MAX
            ),
        ));
    }
    let mut p = Parser {
        s: &json,
        i: 0,
        below: 0,
        token: 0,
        max_depth: depth,
        assoc: true,
        bigint_as_string: false,
        invalid_utf8: flags,
        host,
    };
    match p.parse() {
        Ok(_) => Ok(Value::Bool(true)),
        Err(details) => {
            set_last_error(details);
            Ok(Value::Bool(false))
        }
    }
}

/// `new JsonException($message, $code)` for an error.
fn json_exception(host: &mut dyn Host, details: ErrorDetails) -> Thrown {
    let message = details.message();
    let args = vec![Value::str(message.as_str()), Value::Int(details.code)];
    match host.reflect_new_instance(b"JsonException", args, true) {
        Ok(Value::Object(h)) => Thrown::Object(h),
        Ok(_) => Thrown::error("JsonException", message),
        Err(t) => t,
    }
}

/// Bison's YYMAXDEPTH, which php's generated parser keeps: the entries its
/// stack may have, the initial state included.
const YYMAXDEPTH: usize = 10_000;

struct Parser<'a, 'h> {
    /// How many grammar symbols php's LALR parser has on its stack below
    /// the value being read (see [`Parser::push`]).
    below: usize,
    s: &'a [u8],
    i: usize,
    /// The scanner's `token`: where the last token read starts, which is
    /// where an error is reported.
    token: usize,
    max_depth: i64,
    assoc: bool,
    bigint_as_string: bool,
    /// JSON_INVALID_UTF8_IGNORE / _SUBSTITUTE: what a string does with an
    /// invalid byte (else JSON_ERROR_UTF8).
    invalid_utf8: i64,
    pub(crate) host: &'h mut dyn Host,
}

impl Parser<'_, '_> {
    /// `php_json_yyparse`: one value and nothing after it.
    fn parse(&mut self) -> Result<Value, ErrorDetails> {
        self.parse_value(1)
            .and_then(|v| {
                self.skip_ws();
                if self.i != self.s.len() {
                    return Err(self.unexpected());
                }
                Ok(v)
            })
            .map_err(|code| ErrorDetails::at(code, self.s, self.token))
    }

    /// The generated parser has `n` symbols on its stack above
    /// [`Parser::below`]: a full stack (yyexhaustedlab) is a syntax error
    /// at the token read last.
    fn push(&self, n: usize) -> Result<(), i64> {
        if self.below + n + 1 >= YYMAXDEPTH {
            return Err(JSON_ERROR_SYNTAX);
        }
        Ok(())
    }

    /// A value read with `n` more symbols below it.
    fn nested_value(&mut self, n: usize, depth: i64) -> Result<Value, i64> {
        self.below += n;
        // php's parser keeps its stack on the heap.
        let v = rhp_values::stack::deep(|| self.parse_value(depth));
        self.below -= n;
        v
    }

    /// To the start of the next token.
    fn skip_ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
        self.token = self.i;
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    /// Parse one JSON value at the current position. `depth` is the nesting level
    /// of this value (the top-level value is depth 1).
    fn parse_value(&mut self, depth: i64) -> Result<Value, i64> {
        self.skip_ws();
        let v = match self.peek() {
            Some(b'{') => return self.parse_object(depth),
            Some(b'[') => return self.parse_array(depth),
            Some(b'"') => Value::str(self.parse_string()?),
            Some(b't') => self.parse_literal(b"true", Value::Bool(true))?,
            Some(b'f') => self.parse_literal(b"false", Value::Bool(false))?,
            Some(b'n') => self.parse_literal(b"null", Value::Null)?,
            Some(c) if c == b'-' || c.is_ascii_digit() => self.parse_number()?,
            _ => return Err(self.unexpected()),
        };
        self.push(1)?;
        Ok(v)
    }

    /// PHP_JSON_DEPTH_INC: a container opened at `depth` needs room for
    /// its members, empty or not.
    fn depth_inc(&self, depth: i64) -> Result<(), i64> {
        if depth >= self.max_depth {
            return Err(JSON_ERROR_DEPTH);
        }
        Ok(())
    }

    /// The error for an unexpected token: php's scanner reports a NUL byte
    /// outside a string as a control character, and a string token's own
    /// error (unterminated, bad UTF-8 or escape) before the grammar sees it.
    fn unexpected(&mut self) -> i64 {
        match self.peek() {
            Some(0x00..=0x1f) => JSON_ERROR_CTRL_CHAR,
            Some(b'"') => {
                let at = self.i;
                let r = self.parse_string();
                self.i = at;
                r.err().unwrap_or(JSON_ERROR_SYNTAX)
            }
            Some(0x80..) if self.utf8_len().is_none() => JSON_ERROR_UTF8,
            _ => JSON_ERROR_SYNTAX,
        }
    }

    /// The length of the well-formed UTF-8 character at the cursor (the
    /// scanner's UTF8 rule).
    fn utf8_len(&self) -> Option<usize> {
        let n = match self.peek()? {
            0x00..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return None,
        };
        let c = self.s.get(self.i..self.i + n)?;
        std::str::from_utf8(c).ok().map(|_| n)
    }

    fn parse_literal(&mut self, lit: &[u8], val: Value) -> Result<Value, i64> {
        if self.s[self.i..].starts_with(lit) {
            self.i += lit.len();
            Ok(val)
        } else {
            Err(JSON_ERROR_SYNTAX)
        }
    }

    fn parse_object(&mut self, depth: i64) -> Result<Value, i64> {
        self.i += 1; // consume '{'
        self.push(1)?;
        self.depth_inc(depth)?;
        self.push(2)?;
        let mut pairs: Vec<(Vec<u8>, Value)> = Vec::new();
        // key -> index in `pairs`, for the duplicate check (php's hash
        // update); built once the object outgrows a linear scan
        let mut index: std::collections::HashMap<Vec<u8>, usize> = std::collections::HashMap::new();
        let mut obj: Option<Value> = None;
        self.skip_ws();
        // The members read so far and their comma.
        let mut before = 0;
        if self.peek() == Some(b']') {
            // object_end: `]` closes the wrong container
            self.push(4)?;
            return Err(JSON_ERROR_STATE_MISMATCH);
        }
        if self.peek() != Some(b'}') {
            loop {
                self.skip_ws();
                if self.peek() != Some(b'"') {
                    return Err(self.unexpected());
                }
                let key = self.parse_string()?;
                self.push(3 + before)?;
                self.skip_ws();
                if self.peek() != Some(b':') {
                    return Err(self.unexpected());
                }
                self.i += 1;
                self.push(4 + before)?;
                let val = self.nested_value(4 + before, depth + 1)?;
                // php_json_parser's `member` rule creates the object once
                // its first value is parsed (the object handle's order).
                if obj.is_none() && !self.assoc {
                    obj = Some(self.host.make_object(Vec::new()));
                }
                // php_json_parser_object_update: an object property name may
                // not start with NUL (mangled names).
                if !self.assoc && key.first() == Some(&0) {
                    return Err(JSON_ERROR_INVALID_PROPERTY_NAME);
                }
                // Duplicate keys: last wins (overwrite in place, keep position).
                if pairs.len() < 16 {
                    if let Some(slot) = pairs.iter_mut().find(|(k, _)| *k == key) {
                        slot.1 = val;
                    } else {
                        pairs.push((key, val));
                    }
                } else {
                    if index.is_empty() {
                        index = (pairs.iter().enumerate())
                            .map(|(i, (k, _))| (k.clone(), i))
                            .collect();
                    }
                    match index.entry(key) {
                        std::collections::hash_map::Entry::Occupied(e) => pairs[*e.get()].1 = val,
                        std::collections::hash_map::Entry::Vacant(e) => {
                            pairs.push((e.key().clone(), val));
                            e.insert(pairs.len() - 1);
                        }
                    }
                }
                self.skip_ws();
                match self.peek() {
                    Some(b',') => {
                        self.i += 1;
                        self.push(4)?;
                        before = 2;
                    }
                    Some(b'}') => {
                        self.i += 1;
                        self.push(4)?;
                        break;
                    }
                    Some(b']') => {
                        self.push(4)?;
                        return Err(JSON_ERROR_STATE_MISMATCH);
                    }
                    _ => return Err(self.unexpected()),
                }
            }
        } else {
            self.i += 1;
            self.push(4)?;
        }
        if self.assoc {
            let mut arr = PhpArray::new();
            for (k, v) in pairs {
                arr.insert(ArrayKey::from_bytes(&k), v);
            }
            Ok(Value::Array(arr))
        } else {
            // Decode to an object (stdClass via the host; array fallback
            // otherwise); an empty one is created here (`members: %empty`).
            match obj {
                Some(Value::Object(h)) => {
                    let mut b = h.borrow_mut();
                    for (k, v) in pairs {
                        b.props_mut().insert(rhp_values::PhpStr::from_bytes(k), v);
                    }
                    drop(b);
                    Ok(Value::Object(h))
                }
                _ => Ok(self.host.make_object(pairs)),
            }
        }
    }

    fn parse_array(&mut self, depth: i64) -> Result<Value, i64> {
        self.i += 1; // consume '['
        self.push(1)?;
        self.depth_inc(depth)?;
        self.push(2)?;
        let mut arr = PhpArray::new();
        self.skip_ws();
        match self.peek() {
            Some(b']') => {
                self.i += 1;
                self.push(4)?;
                return Ok(Value::Array(arr));
            }
            // array_end: `}` closes the wrong container
            Some(b'}') => {
                self.push(4)?;
                return Err(JSON_ERROR_STATE_MISMATCH);
            }
            _ => {}
        }
        // The elements read so far and their comma.
        let mut before = 0;
        loop {
            let val = self.nested_value(2 + before, depth + 1)?;
            arr.push(val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                    self.push(4)?;
                    before = 2;
                }
                Some(b']') => {
                    self.i += 1;
                    self.push(4)?;
                    break;
                }
                Some(b'}') => {
                    self.push(4)?;
                    return Err(JSON_ERROR_STATE_MISMATCH);
                }
                _ => return Err(self.unexpected()),
            }
        }
        Ok(Value::Array(arr))
    }

    /// Parse a `"`-delimited JSON string into decoded UTF-8 bytes.
    fn parse_string(&mut self) -> Result<Vec<u8>, i64> {
        self.i += 1; // consume opening '"'
        let mut out = Vec::new();
        loop {
            let c = self.peek().ok_or(JSON_ERROR_SYNTAX)?;
            match c {
                b'"' => {
                    self.i += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.i += 1;
                    let e = self.peek().ok_or(JSON_ERROR_SYNTAX)?;
                    self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => self.parse_unicode_escape(&mut out)?,
                        _ => return Err(JSON_ERROR_SYNTAX),
                    }
                }
                // Literal control characters are not allowed in JSON strings.
                0x00..=0x1f => return Err(JSON_ERROR_CTRL_CHAR),
                0x80.. => match self.utf8_len() {
                    Some(n) => {
                        out.extend_from_slice(&self.s[self.i..self.i + n]);
                        self.i += n;
                    }
                    // one invalid byte at a time (the scanner's ANY)
                    None if self.invalid_utf8 & JSON_INVALID_UTF8_SUBSTITUTE != 0 => {
                        out.extend_from_slice("\u{fffd}".as_bytes());
                        self.i += 1;
                    }
                    None if self.invalid_utf8 & JSON_INVALID_UTF8_IGNORE != 0 => self.i += 1,
                    None => return Err(JSON_ERROR_UTF8),
                },
                _ => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }

    /// Parse a `\uXXXX` escape (the `\u` already consumed), handling UTF-16
    /// surrogate pairs. Appends UTF-8 bytes to `out`.
    fn parse_unicode_escape(&mut self, out: &mut Vec<u8>) -> Result<(), i64> {
        let hi = self.read_hex4()?;
        let cp = if (0xD800..=0xDBFF).contains(&hi) {
            // High surrogate: require a following \uDC00..\uDFFF.
            if self.peek() == Some(b'\\') && self.s.get(self.i + 1) == Some(&b'u') {
                self.i += 2;
                // the scanner's UTF16_4 rule or none: a bad second escape
                // leaves the first one unpaired
                let lo = self.read_hex4().map_err(|_| JSON_ERROR_UTF16)?;
                if !(0xDC00..=0xDFFF).contains(&lo) {
                    return Err(JSON_ERROR_UTF16);
                }
                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
            } else {
                return Err(JSON_ERROR_UTF16);
            }
        } else if (0xDC00..=0xDFFF).contains(&hi) {
            // Lone low surrogate.
            return Err(JSON_ERROR_UTF16);
        } else {
            hi
        };
        match char::from_u32(cp) {
            Some(ch) => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                Ok(())
            }
            None => Err(JSON_ERROR_UTF16),
        }
    }

    fn read_hex4(&mut self) -> Result<u32, i64> {
        if self.i + 4 > self.s.len() {
            return Err(JSON_ERROR_SYNTAX);
        }
        let mut v: u32 = 0;
        for _ in 0..4 {
            let d = match self.s[self.i] {
                b'0'..=b'9' => (self.s[self.i] - b'0') as u32,
                b'a'..=b'f' => (self.s[self.i] - b'a' + 10) as u32,
                b'A'..=b'F' => (self.s[self.i] - b'A' + 10) as u32,
                _ => return Err(JSON_ERROR_SYNTAX),
            };
            v = v * 16 + d;
            self.i += 1;
        }
        Ok(v)
    }

    fn digit_at(&self, i: usize) -> bool {
        self.s.get(i).is_some_and(u8::is_ascii_digit)
    }

    /// Parse a strict-JSON number: `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`.
    /// A `.` or `e` without its digits is not part of it but the next token.
    fn parse_number(&mut self) -> Result<Value, i64> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        // Integer part.
        match self.peek() {
            Some(b'0') => self.i += 1, // single leading zero only
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
            }
            _ => return Err(JSON_ERROR_SYNTAX),
        }
        let mut is_float = false;
        // Fraction.
        if self.peek() == Some(b'.') && self.digit_at(self.i + 1) {
            is_float = true;
            self.i += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.i += 1;
            }
        }
        // Exponent.
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let sign = matches!(self.s.get(self.i + 1), Some(b'+' | b'-')) as usize;
            if self.digit_at(self.i + 1 + sign) {
                is_float = true;
                self.i += 1 + sign;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
            }
        }
        let text = std::str::from_utf8(&self.s[start..self.i]).unwrap();
        if is_float {
            return Ok(Value::Float(text.parse::<f64>().unwrap_or(f64::INFINITY)));
        }
        match text.parse::<i64>() {
            Ok(n) => Ok(Value::Int(n)),
            Err(_) => {
                // Integer out of i64 range.
                if self.bigint_as_string {
                    Ok(Value::str(text.as_bytes()))
                } else {
                    Ok(Value::Float(text.parse::<f64>().unwrap_or(f64::INFINITY)))
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// json_last_error / json_last_error_msg
// ---------------------------------------------------------------------------

fn fn_json_last_error(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(get_last_error().code))
}

fn fn_json_last_error_msg(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::str(get_last_error().message()))
}

// ---------------------------------------------------------------------------
// registration + constants
// ---------------------------------------------------------------------------

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("json_encode", fn_json_encode),
            ("json_decode", fn_json_decode),
            ("json_validate", fn_json_validate),
            ("json_last_error", fn_json_last_error),
            ("json_last_error_msg", fn_json_last_error_msg),
        ],
    );
}

/// The `JSON_*` constants (chained into the engine's `constants()` table).
pub fn json_constants() -> Vec<(&'static str, Value)> {
    vec![
        ("JSON_ERROR_NONE", Value::Int(JSON_ERROR_NONE)),
        ("JSON_ERROR_DEPTH", Value::Int(JSON_ERROR_DEPTH)),
        (
            "JSON_ERROR_STATE_MISMATCH",
            Value::Int(JSON_ERROR_STATE_MISMATCH),
        ),
        ("JSON_ERROR_CTRL_CHAR", Value::Int(JSON_ERROR_CTRL_CHAR)),
        ("JSON_ERROR_SYNTAX", Value::Int(JSON_ERROR_SYNTAX)),
        ("JSON_ERROR_UTF8", Value::Int(JSON_ERROR_UTF8)),
        ("JSON_ERROR_RECURSION", Value::Int(JSON_ERROR_RECURSION)),
        ("JSON_ERROR_INF_OR_NAN", Value::Int(JSON_ERROR_INF_OR_NAN)),
        (
            "JSON_ERROR_UNSUPPORTED_TYPE",
            Value::Int(JSON_ERROR_UNSUPPORTED_TYPE),
        ),
        (
            "JSON_ERROR_INVALID_PROPERTY_NAME",
            Value::Int(JSON_ERROR_INVALID_PROPERTY_NAME),
        ),
        ("JSON_ERROR_UTF16", Value::Int(JSON_ERROR_UTF16)),
        (
            "JSON_ERROR_NON_BACKED_ENUM",
            Value::Int(JSON_ERROR_NON_BACKED_ENUM),
        ),
        ("JSON_HEX_TAG", Value::Int(JSON_HEX_TAG)),
        ("JSON_HEX_AMP", Value::Int(JSON_HEX_AMP)),
        ("JSON_HEX_APOS", Value::Int(JSON_HEX_APOS)),
        ("JSON_HEX_QUOT", Value::Int(JSON_HEX_QUOT)),
        ("JSON_FORCE_OBJECT", Value::Int(JSON_FORCE_OBJECT)),
        ("JSON_NUMERIC_CHECK", Value::Int(JSON_NUMERIC_CHECK)),
        ("JSON_UNESCAPED_SLASHES", Value::Int(JSON_UNESCAPED_SLASHES)),
        ("JSON_PRETTY_PRINT", Value::Int(JSON_PRETTY_PRINT)),
        ("JSON_UNESCAPED_UNICODE", Value::Int(JSON_UNESCAPED_UNICODE)),
        (
            "JSON_PARTIAL_OUTPUT_ON_ERROR",
            Value::Int(JSON_PARTIAL_OUTPUT_ON_ERROR),
        ),
        (
            "JSON_PRESERVE_ZERO_FRACTION",
            Value::Int(JSON_PRESERVE_ZERO_FRACTION),
        ),
        (
            "JSON_UNESCAPED_LINE_TERMINATORS",
            Value::Int(JSON_UNESCAPED_LINE_TERMINATORS),
        ),
        (
            "JSON_INVALID_UTF8_IGNORE",
            Value::Int(JSON_INVALID_UTF8_IGNORE),
        ),
        (
            "JSON_INVALID_UTF8_SUBSTITUTE",
            Value::Int(JSON_INVALID_UTF8_SUBSTITUTE),
        ),
        ("JSON_THROW_ON_ERROR", Value::Int(JSON_THROW_ON_ERROR)),
        ("JSON_OBJECT_AS_ARRAY", Value::Int(JSON_OBJECT_AS_ARRAY)),
        ("JSON_BIGINT_AS_STRING", Value::Int(JSON_BIGINT_AS_STRING)),
    ]
}

#[cfg(test)]
mod tests;
