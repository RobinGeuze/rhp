//! The PCRE `preg_*` builtin family: ext/pcre/php_pcre.c's glue over the
//! real PCRE2 (see [`super`] for the library and its per-thread state).
//!
//! Matching is PCRE2's own, so every construct behaves as in php. This file
//! ports php's part: delimiter and modifier parsing, the compiled-pattern
//! cache, `$matches` shaping, php's `$1`/`\1`/`${1}` replacements, the
//! empty-match iteration and preg_last_error().
//!
//! ## Byte semantics
//! php strings are *byte* strings, and so is PCRE2's 8-bit API: patterns and
//! subjects are passed as raw `&[u8]` with an explicit length (no UTF-8
//! decoding, no NUL-termination assumptions). Byte offsets reported for
//! `PREG_OFFSET_CAPTURE` are therefore identical to php's.
//!
//! ## Modifiers → compile options
//! The trailing modifier letters map to PCRE2 compile options exactly as php
//! maps them: `i`=CASELESS, `m`=MULTILINE, `n`=NO_AUTO_CAPTURE, `s`=DOTALL,
//! `x`=EXTENDED, `A`=ANCHORED, `D`=DOLLAR_ENDONLY, `U`=UNGREEDY,
//! `J`=DUPNAMES, `r`=EXTRA_CASELESS_RESTRICT (PCRE2 10.43+),
//! `u`=UTF|UCP|NEVER_BACKSLASH_C. `S` and `X` are accepted as no-ops (as php
//! does); any other modifier letter is rejected → `false`/`null`.
//!
//! ## Empty-match iteration
//! Global operations (`preg_match_all`, `preg_replace*`, `preg_split`) replicate
//! php's exact empty-match handling: after an empty match, the next attempt is
//! retried with `PCRE2_ANCHORED | PCRE2_NOTEMPTY_ATSTART`, and only on failure
//! is the start advanced by one code unit (one byte, or one UTF-8 character
//! under `u`).

use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, PhpStr, Value};

use crate::ext::pcre;
use crate::ext::pcre::sys::*;
use crate::ext::pcre::{JitIssue, Ovector, Regex};
use crate::{Host, Thrown};

// `preg_last_error()` codes.
const PREG_NO_ERROR: i64 = 0;
const PREG_INTERNAL_ERROR: i64 = 1;
const PREG_BACKTRACK_LIMIT_ERROR: i64 = 2;
const PREG_RECURSION_LIMIT_ERROR: i64 = 3;
const PREG_BAD_UTF8_ERROR: i64 = 4;
const PREG_BAD_UTF8_OFFSET_ERROR: i64 = 5;
const PREG_JIT_STACKLIMIT_ERROR: i64 = 6;

thread_local! {
    /// `PCRE_G(error_code)`: reset at the start of every regex operation.
    static LAST_ERROR: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn reset_state() {
    set_last_error(0);
    pcre::reset();
}

fn set_last_error(code: i64) {
    LAST_ERROR.with(|c| c.set(code));
}

/// `pcre_handle_exec_error`: map a PCRE2 match error code to php's.
fn set_exec_error(rc: i32) {
    let code = match rc {
        PCRE2_ERROR_MATCHLIMIT => PREG_BACKTRACK_LIMIT_ERROR,
        PCRE2_ERROR_DEPTHLIMIT => PREG_RECURSION_LIMIT_ERROR,
        PCRE2_ERROR_BADUTFOFFSET => PREG_BAD_UTF8_OFFSET_ERROR,
        PCRE2_ERROR_JIT_STACKLIMIT => PREG_JIT_STACKLIMIT_ERROR,
        rc if (PCRE2_ERROR_UTF8_ERR21..=PCRE2_ERROR_UTF8_ERR1).contains(&rc) => PREG_BAD_UTF8_ERROR,
        _ => PREG_INTERNAL_ERROR,
    };
    set_last_error(code);
}

// PCRE flag constants (mirrored into the registry's `constants()`; see `preg_constants`).
const PREG_PATTERN_ORDER: i64 = 1;
const PREG_SET_ORDER: i64 = 2;
const PREG_OFFSET_CAPTURE: i64 = 256;
const PREG_SPLIT_NO_EMPTY: i64 = 1;
const PREG_SPLIT_DELIM_CAPTURE: i64 = 2;
const PREG_SPLIT_OFFSET_CAPTURE: i64 = 4;
const PREG_UNMATCHED_AS_NULL: i64 = 512;
const PREG_GREP_INVERT: i64 = 1;

/// One match from `start`; a PCRE2 error sets preg_last_error() and is `Err`.
fn find_at(re: &Regex, subject: &PhpStr, start: usize) -> Result<Option<Ovector>, ()> {
    re.find_at(subject, start).map_err(set_exec_error)
}

// ---------------------------------------------------------------------------
// small shared helpers
// ---------------------------------------------------------------------------

/// An array entry or a callback's result as a string (zval_get_string): an
/// array warns, an object goes through `__toString` or throws.
fn entry_str(host: &mut dyn Host, v: &Value) -> Result<PhpStr, Thrown> {
    crate::zend::zpp::zval_get_zstr(host, v)
}

/// `(int)` of a value (after deref). Default when the arg is absent.
fn int_arg(args: &[Value], i: usize, default: i64) -> i64 {
    args.get(i)
        .map(|v| conv::to_int(&deref(v)))
        .unwrap_or(default)
}

// ---------------------------------------------------------------------------
// pattern parsing: `/body/flags`, `#body#flags`, `(body)flags`, …
// ---------------------------------------------------------------------------

/// pcre_get_compiled_regex_cache: a cached pattern, or parse and compile it.
/// A failed compile or a JIT problem warns from builtin `fname` right away,
/// as php does; `None` means the pattern did not compile.
pub(crate) fn compile_warn(
    host: &mut dyn Host,
    fname: &str,
    pattern: &[u8],
) -> Result<Option<Rc<Regex>>, Thrown> {
    set_last_error(PREG_NO_ERROR);
    if let Some(re) = pcre::cache_get(pattern) {
        return Ok(Some(re));
    }
    let mut warnings = Vec::new();
    let mut jit_issue = None;
    let re = compile_inner(pattern, &mut jit_issue);
    // A JIT failure also sets PREG_INTERNAL_ERROR in php, but every preg_*
    // caller resets the code before matching.
    warnings.extend(jit_issue.map(|i| jit_warning(i).into_bytes()));
    let re = match re {
        Ok(re) => Some(pcre::cache_put(pattern, re)),
        Err(m) => {
            warnings.push(m);
            set_last_error(PREG_INTERNAL_ERROR);
            None
        }
    };
    let err = LAST_ERROR.with(|c| c.get());
    for m in warnings {
        crate::warn(host, fname, &m)?;
    }
    // A warning handler may have run preg functions of its own.
    set_last_error(err);
    Ok(re)
}

/// pcre_get_compiled_regex_cache for a C caller (ext/fileinfo's libmagic):
/// [`compile_warn`], but preg_last_error() only changes when the pattern
/// does not compile, as in php.
pub(crate) fn regex_cache(
    host: &mut dyn Host,
    fname: &str,
    pattern: &[u8],
) -> Result<Option<Rc<Regex>>, Thrown> {
    let before = LAST_ERROR.with(|c| c.get());
    let re = compile_warn(host, fname, pattern)?;
    if re.is_some() {
        set_last_error(before);
    }
    Ok(re)
}

/// php_pcre_match_impl without subpatterns or an offset, for a C caller:
/// the bounds of the first match. `Err` is a match error, which
/// preg_last_error() reports.
pub(crate) fn match_impl(re: &Regex, subject: &[u8]) -> Result<Option<(usize, usize)>, ()> {
    set_last_error(PREG_NO_ERROR);
    let found = re.find_at(subject, 0).map_err(set_exec_error)?;
    Ok(found.and_then(|ov| ov[0]))
}

/// php_pcre_replace_impl with a replacement string, for a C caller: the
/// result and the number of replacements, `None` on a match error.
pub(crate) fn replace_impl(
    re: &Regex,
    subject: &[u8],
    rep: &[u8],
    limit: i64,
) -> Option<(Vec<u8>, usize)> {
    set_last_error(PREG_NO_ERROR);
    let subject = PhpStr::from_slice(subject);
    let mut count = 0;
    replace_driver(re, &subject, limit, &mut count, |ov, out| {
        expand(rep, |g| group_bytes(ov, &subject, g).unwrap_or(b""), out);
        true
    })
    .map(|b| (b.to_vec(), count))
}

/// php's warning for a failed pcre2_jit_compile.
fn jit_warning(issue: JitIssue) -> String {
    match issue {
        JitIssue::NoMemory => "Allocation of JIT memory failed, PCRE JIT will be disabled. \
             This is likely caused by security restrictions. \
             Either grant PHP permission to allocate executable memory, or set pcre.jit=0"
            .to_string(),
        JitIssue::Failed(m) => format!("JIT compilation failed: {m}"),
    }
}

/// Match `subject` against a fixed `/body/flags` pattern the way an extension
/// does through pcre_get_compiled_regex + pcre2_match (filter's email check):
/// the shared pattern cache and match limits, and an error counts as no
/// match. `preg_last_error()` is not reset. The one diagnostic is php's JIT
/// warning (from builtin `fname`) when the first compile's JIT step fails.
pub(crate) fn fixed_pattern_matches(
    host: &mut dyn Host,
    fname: &str,
    pattern: &'static [u8],
    subject: &[u8],
) -> Result<bool, Thrown> {
    let re = match pcre::cache_get(pattern) {
        Some(re) => re,
        None => {
            let mut jit_issue = None;
            let re = compile_inner(pattern, &mut jit_issue).expect("fixed pattern compiles");
            let re = pcre::cache_put(pattern, re);
            if let Some(issue) = jit_issue {
                let internal = matches!(issue, JitIssue::Failed(_));
                let warned = crate::warn(host, fname, &jit_warning(issue));
                // php_pcre.c: pcre_handle_exec_error(PCRE2_ERROR_INTERNAL),
                // which nothing on this path resets.
                if internal {
                    set_last_error(PREG_INTERNAL_ERROR);
                }
                warned?;
            }
            re
        }
    };
    Ok(matches!(re.find_at(subject, 0), Ok(Some(_))))
}

/// The error is a warning's text; it names a byte of the pattern as it is.
fn compile_inner(pattern: &[u8], jit_issue: &mut Option<JitIssue>) -> Result<Regex, Vec<u8>> {
    let naming = |before: &str, b: u8, after: &str| {
        let mut m = before.as_bytes().to_vec();
        m.push(b);
        m.extend_from_slice(after.as_bytes());
        m
    };
    // Leading whitespace is skipped; the next byte is the delimiter.
    let start = pattern
        .iter()
        .position(|b| !b" \t\n\r\x0b\x0c".contains(b))
        .ok_or_else(|| b"Empty regular expression".to_vec())?;
    let delim = pattern[start];
    // SAFETY: isalnum takes an unsigned char's value. (It reads the locale
    // setlocale() set, as pcre2_maketables does.)
    let alnum = unsafe { libc::isalnum(delim as libc::c_int) } != 0;
    if alnum || delim == b'\\' || delim == 0 {
        return Err("Delimiter must not be alphanumeric, backslash, or NUL byte".into());
    }
    let close = match delim {
        b'(' => b')',
        b'{' => b'}',
        b'[' => b']',
        b'<' => b'>',
        d => d,
    };
    let bracketed = delim != close;
    let body_start = start + 1;
    let mut i = body_start;
    let mut depth = 1usize;
    let close_pos = loop {
        if i >= pattern.len() {
            return Err(if bracketed {
                naming("No ending matching delimiter '", close, "' found")
            } else {
                naming("No ending delimiter '", close, "' found")
            });
        }
        let b = pattern[i];
        if b == b'\\' && i + 1 < pattern.len() {
            i += 2;
            continue;
        }
        if b == close {
            depth -= 1;
            if !bracketed || depth == 0 {
                break i;
            }
        } else if bracketed && b == delim {
            depth += 1;
        }
        i += 1;
    };

    let body = &pattern[body_start..close_pos];
    let flag_bytes = &pattern[close_pos + 1..];

    // Translate trailing modifier letters into PCRE2 compile options.
    let mut options: u32 = 0;
    let mut extra: u32 = 0;
    for &f in flag_bytes {
        match f {
            b'i' => options |= PCRE2_CASELESS,
            b'm' => options |= PCRE2_MULTILINE,
            b'n' => options |= PCRE2_NO_AUTO_CAPTURE,
            b's' => options |= PCRE2_DOTALL,
            b'x' => options |= PCRE2_EXTENDED,
            b'A' => options |= PCRE2_ANCHORED,
            b'D' => options |= PCRE2_DOLLAR_ENDONLY,
            b'r' if pcre::HAVE_CASELESS_RESTRICT => extra |= PCRE2_EXTRA_CASELESS_RESTRICT,
            b'U' => options |= PCRE2_UNGREEDY,
            b'J' => options |= PCRE2_DUPNAMES,
            // `u`: UTF mode + Unicode properties (UCP is what makes \d\w\s match
            // non-ASCII, exactly as php's `u` modifier does).
            // \C is unsafe in UTF mode: php forbids it (GH-21134).
            b'u' => options |= PCRE2_UTF | PCRE2_UCP | PCRE2_NEVER_BACKSLASH_C,
            // php accepts these for backward compatibility; both are no-ops here.
            b'S' | b'X' | b' ' | b'\n' | b'\r' => {}
            0 => return Err("NUL byte is not a valid modifier".into()),
            c => return Err(naming("Unknown modifier '", c, "'")),
        }
    }

    Regex::compile(body, options, extra, jit_issue).map_err(|e| {
        // \C under an in-pattern (*UTF): php's own check, without an offset.
        if e.code == pcre::PCRE2_ERROR_INTERNAL {
            return format!("Compilation failed: {}", e.message).into_bytes();
        }
        // php 8.5.10+ (GH-21134) words the \C-under-`u` error itself.
        let msg = if e.code == PCRE2_ERROR_BACKSLASH_C_CALLER_DISABLED {
            "using \\C is incompatible with the 'u' modifier".to_string()
        } else {
            e.message
        };
        format!("Compilation failed: {msg} at offset {}", e.offset).into_bytes()
    })
}

// ---------------------------------------------------------------------------
// building the `$matches` array for one match
// ---------------------------------------------------------------------------

/// The highest group index that participated in this match (group 0 always
/// does). php trims *trailing* unmatched groups from `$matches`.
fn last_participating(ov: &Ovector) -> usize {
    let mut last = 0;
    for (i, g) in ov.iter().enumerate() {
        if g.is_some() {
            last = i;
        }
    }
    last
}

/// The bytes of group `i`, or `None` if it did not participate.
fn group_bytes<'a>(ov: &Ovector, subject: &'a [u8], i: usize) -> Option<&'a [u8]> {
    ov.get(i).and_then(|o| *o).map(|(s, e)| &subject[s..e])
}

/// The value for one capture group in the result array. Honours
/// `PREG_OFFSET_CAPTURE` (wrap as `[text, offset]`) and `PREG_UNMATCHED_AS_NULL`.
fn group_value(
    ov: &Ovector,
    subject: &[u8],
    i: usize,
    offset_capture: bool,
    unmatched_null: bool,
) -> Value {
    match ov.get(i).and_then(|o| *o) {
        Some((s, e)) => {
            let val = Value::str(&subject[s..e]);
            if offset_capture {
                pair(val, s as i64)
            } else {
                val
            }
        }
        None => {
            let empty = if unmatched_null {
                Value::Null
            } else {
                Value::str("")
            };
            if offset_capture {
                pair(empty, -1)
            } else {
                empty
            }
        }
    }
}

/// A two-element `[value, offset]` array, as `PREG_OFFSET_CAPTURE` produces.
fn pair(value: Value, offset: i64) -> Value {
    let mut a = PhpArray::new();
    a.push(value);
    a.push(Value::Int(offset));
    Value::Array(a)
}

/// Build a single match's `$matches` array: group 0, then each group (named
/// groups appear *by name first, then by index*, exactly as php orders them).
fn build_match(
    ov: &Ovector,
    subject: &[u8],
    names: &[Option<PhpStr>],
    offset_capture: bool,
    unmatched_null: bool,
) -> PhpArray {
    // php trims trailing unmatched groups, unless PREG_UNMATCHED_AS_NULL.
    let last = if unmatched_null {
        ov.len() - 1
    } else {
        last_participating(ov)
    };
    let mut arr = PhpArray::new();
    for i in 0..=last {
        let val = group_value(ov, subject, i, offset_capture, unmatched_null);
        if let Some(name) = names.get(i).and_then(|o| o.as_ref()) {
            // add_named: under (?J) several groups share a name; an unset
            // one never replaces a set one.
            let key = ArrayKey::Str(name.clone());
            let unset = ov.get(i).and_then(|o| *o).is_none();
            if !unset || arr.get(&key).is_none() {
                arr.insert(key, val.clone());
            }
        }
        arr.insert(ArrayKey::Int(i as i64), val);
    }
    if let Some(m) = &ov.mark {
        arr.insert(ArrayKey::Str(PhpStr::from("MARK")), Value::str(m.clone()));
    }
    arr
}

/// Write an out-value through a by-reference `$matches`/`$count` argument.
/// As for the sort functions: the compiler passes arg 2 as a `Value::Ref`; if it is
/// not a ref (the optional out-param was omitted), this is a no-op.
fn write_ref(host: &mut dyn Host, arg: Option<&Value>, value: Value) -> Result<(), Thrown> {
    match arg {
        // ZEND_TRY_ASSIGN_REF_*: a typed reference checks the value.
        Some(Value::Ref(rc)) => host.assign_ref(rc, value),
        _ => Ok(()),
    }
}

/// php_do_pcre_match after the compile, up to the first match attempt: the
/// offset check, `$matches = []`, the flags check, then the start offset (a
/// negative one counts from the end, clamped to 0; one past the subject
/// fails with PREG_INTERNAL_ERROR). `Ok(None)` means return false.
fn match_setup(
    host: &mut dyn Host,
    f: &str,
    global: bool,
    subject: &[u8],
    flags: i64,
    offset: i64,
    matches: Option<&Value>,
) -> Result<Option<usize>, Thrown> {
    if offset == i64::MIN {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "{f}(): Argument #5 ($offset) must be greater than {}",
                i64::MIN
            ),
        ));
    }
    write_ref(host, matches, Value::Array(PhpArray::new()))?;
    let order = flags & 0xff;
    if order != 0 && (!global || !(PREG_PATTERN_ORDER..=PREG_SET_ORDER).contains(&order)) {
        return Err(Thrown::error(
            "ValueError",
            format!("{f}(): Argument #4 ($flags) must be a PREG_* constant"),
        ));
    }
    let len = subject.len() as i64;
    let start = if offset < 0 {
        if offset.unsigned_abs() <= len as u64 {
            len + offset
        } else {
            0
        }
    } else {
        offset
    };
    if start > len {
        set_last_error(PREG_INTERNAL_ERROR);
        return Ok(None);
    }
    Ok(Some(start as usize))
}

// ---------------------------------------------------------------------------
// preg_match
// ---------------------------------------------------------------------------

fn fn_preg_match(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(re) = compile_warn(
        host,
        "preg_match",
        &conv::to_str(&args[0]),
    )?
    else {
        return Ok(Value::Bool(false));
    };
    let subject = conv::to_str(&args[1]);
    let flags = int_arg(args, 3, 0);
    let offset = int_arg(args, 4, 0);
    let Some(offset) = match_setup(
        host,
        "preg_match",
        false,
        &subject,
        flags,
        offset,
        args.get(2),
    )?
    else {
        return Ok(Value::Bool(false));
    };
    let offset_capture = flags & PREG_OFFSET_CAPTURE != 0;
    let unmatched_null = flags & PREG_UNMATCHED_AS_NULL != 0;

    match find_at(&re, &subject, offset) {
        Ok(Some(ov)) => {
            if let Some(m @ Value::Ref(_)) = args.get(2) {
                let arr = build_match(&ov, &subject, re.names(), offset_capture, unmatched_null);
                write_ref(host, Some(m), Value::Array(arr))?;
            }
            Ok(Value::Int(1))
        }
        // (match_setup made `$matches` an empty array.)
        Ok(None) => Ok(Value::Int(0)),
        Err(()) => Ok(Value::Bool(false)),
    }
}

// ---------------------------------------------------------------------------
// preg_match_all
// ---------------------------------------------------------------------------

fn fn_preg_match_all(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(re) = compile_warn(
        host,
        "preg_match_all",
        &conv::to_str(&args[0]),
    )?
    else {
        return Ok(Value::Bool(false));
    };
    let subject = conv::to_str(&args[1]);
    let flags = int_arg(args, 3, 0);
    let offset = int_arg(args, 4, 0);
    let Some(offset) = match_setup(
        host,
        "preg_match_all",
        true,
        &subject,
        flags,
        offset,
        args.get(2),
    )?
    else {
        return Ok(Value::Bool(false));
    };
    // The ordering flag lives in the low bits; default is PREG_PATTERN_ORDER.
    let set_order = flags & 0xff == PREG_SET_ORDER;
    let offset_capture = flags & PREG_OFFSET_CAPTURE != 0;
    let unmatched_null = flags & PREG_UNMATCHED_AS_NULL != 0;
    let names = re.names();
    let ngroups = re.ncaptures() + 1;

    // On an error php still fills `$matches` with what it found before it,
    // then returns false.
    let mut all = Vec::new();
    let ok = re
        .find_all(&subject, offset, usize::MAX, &mut all)
        .map_err(set_exec_error)
        .is_ok();

    let count = all.len();
    let returned = if ok {
        Value::Int(count as i64)
    } else {
        Value::Bool(false)
    };
    if !matches!(args.get(2), Some(Value::Ref(_))) {
        return Ok(returned);
    }
    let result = if set_order {
        // SET_ORDER: an array of per-match arrays (each like preg_match's).
        let mut outer = PhpArray::new();
        for ov in &all {
            outer.push(Value::Array(build_match(
                ov,
                &subject,
                names,
                offset_capture,
                unmatched_null,
            )));
        }
        outer
    } else {
        // PATTERN_ORDER: one array per group (named group by name then index).
        // All groups are included (no trailing trim), even with zero matches.
        let mut outer = PhpArray::new();
        for i in 0..ngroups {
            let mut col = PhpArray::new();
            for ov in &all {
                col.push(group_value(ov, &subject, i, offset_capture, unmatched_null));
            }
            if let Some(name) = names.get(i).and_then(|o| o.as_ref()) {
                outer.insert(
                    ArrayKey::Str(name.clone()),
                    Value::Array(col.clone()),
                );
            }
            outer.insert(ArrayKey::Int(i as i64), Value::Array(col));
        }
        // `$matches['MARK'][$n]` for each match that passed a mark.
        let mut marks = PhpArray::new();
        for (n, ov) in all.iter().enumerate() {
            if let Some(m) = &ov.mark {
                marks.insert(ArrayKey::Int(n as i64), Value::str(m.clone()));
            }
        }
        if !marks.is_empty() {
            outer.insert(ArrayKey::Str(PhpStr::from("MARK")), Value::Array(marks));
        }
        outer
    };

    write_ref(host, args.get(2), Value::Array(result))?;
    Ok(returned)
}

// ---------------------------------------------------------------------------
// replacement template expansion (`$1`, `\1`, `${1}`)
// ---------------------------------------------------------------------------

/// Expand one replacement template against a match, appending bytes to `out`.
///
/// php backreference rules (verified against php 8.5.8):
/// - `$1`, `\1` → group 1; `$12`/`\12` read *up to two* digits (so `$12` is
///   group 12, not group 1 then `'2'`); an out-of-range group yields "".
/// - `${12}` reads all digits inside the braces.
/// - `\$` → literal `$`; `\\` → literal `\`; `\` + other → kept verbatim
///   (`\n` stays `\n`). `$` not followed by a digit or `{` is a literal `$`.
fn expand<'a>(template: &[u8], group: impl Fn(usize) -> &'a [u8], out: &mut Vec<u8>) {
    let b = template;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'$' => {
                if i + 1 < b.len() && b[i + 1] == b'{' {
                    // ${ digits }
                    let mut j = i + 2;
                    let ds = j;
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j > ds && j < b.len() && b[j] == b'}' {
                        let n: usize = std::str::from_utf8(&b[ds..j])
                            .unwrap()
                            .parse()
                            .unwrap_or(usize::MAX);
                        out.extend_from_slice(group(n));
                        i = j + 1;
                    } else {
                        out.push(b'$');
                        i += 1;
                    }
                } else if let Some(n) = read_num(b, i + 1) {
                    out.extend_from_slice(group(n.0));
                    i = n.1;
                } else {
                    out.push(b'$');
                    i += 1;
                }
            }
            b'\\' => {
                if i + 1 >= b.len() {
                    out.push(b'\\');
                    i += 1;
                } else if let Some(n) = read_num(b, i + 1) {
                    out.extend_from_slice(group(n.0));
                    i = n.1;
                } else if b[i + 1] == b'\\' {
                    out.push(b'\\');
                    i += 2;
                } else if b[i + 1] == b'$' {
                    out.push(b'$');
                    i += 2;
                } else {
                    out.push(b'\\');
                    out.push(b[i + 1]);
                    i += 2;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
}

/// Read up to two decimal digits starting at `start`; returns (group, next_idx).
fn read_num(b: &[u8], start: usize) -> Option<(usize, usize)> {
    if start >= b.len() || !b[start].is_ascii_digit() {
        return None;
    }
    let mut j = start + 1;
    if j < b.len() && b[j].is_ascii_digit() {
        j += 1; // at most two digits
    }
    let n: usize = std::str::from_utf8(&b[start..j]).unwrap().parse().ok()?;
    Some((n, j))
}

// ---------------------------------------------------------------------------
// the core replace driver (shared by preg_replace / preg_replace_callback)
// ---------------------------------------------------------------------------

/// Replace matches in `subject`; without a match the result is `subject`
/// itself (zend_string_copy). `make_rep` appends the
/// replacement for each match as it is found (template expansion or a
/// callback) and returns false to stop. `count` grows with each match, also
/// of a subject that then fails. `limit < 0` means unlimited. `None` on a
/// PCRE2 error, or when `make_rep` stopped (PREG_INTERNAL_ERROR, as php's
/// error path sets for a match count); either sets preg_last_error().
fn replace_driver<F>(
    re: &Regex,
    subject: &PhpStr,
    limit: i64,
    count: &mut usize,
    mut make_rep: F,
) -> Option<PhpStr>
where
    F: FnMut(&Ovector, &mut Vec<u8>) -> bool,
{
    let max = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut out: Vec<u8> = Vec::new();
    let mut last = 0usize;
    let mut n = 0usize;
    if max > 0 {
        for m in re.matches(subject, 0) {
            let ov = m.map_err(set_exec_error).ok()?;
            let (s, e) = ov[0].unwrap();
            *count += 1;
            if n == 0 {
                out.reserve(subject.len());
            }
            out.extend_from_slice(&subject[last..s]);
            if !make_rep(&ov, &mut out) {
                set_last_error(PREG_INTERNAL_ERROR);
                return None;
            }
            last = e;
            n += 1;
            if n == max {
                break;
            }
        }
    }
    if n == 0 {
        return Some(subject.clone());
    }
    out.extend_from_slice(&subject[last.min(subject.len())..]);
    Some(PhpStr::from_vec(out))
}

/// An `array|string` argument: an array's entries become strings one by one,
/// for each subject anew, as php_pcre_replace_array converts them.
enum StrOrArray {
    Str(PhpStr),
    Array(PhpArray),
}

impl StrOrArray {
    fn of(v: &Value) -> StrOrArray {
        match deref(v) {
            Value::Array(a) => StrOrArray::Array(a),
            other => StrOrArray::Str(conv::to_str(&other)),
        }
    }
}

/// `EG(exception)` of a replace loop: php goes on with the next subject
/// while one is pending, so arrays among them still warn.
#[derive(Default)]
struct Pending(Option<Thrown>);

impl Pending {
    fn raise(&mut self, host: &mut dyn Host, t: Thrown) {
        self.0 = Some(match self.0.take() {
            None => t,
            Some(p) => host.chain_thrown(t, p),
        });
    }

    /// `zval_get_tmp_string`: a failed conversion is an empty string.
    fn get_string(&mut self, host: &mut dyn Host, v: &Value) -> PhpStr {
        self.try_get_string(host, v).unwrap_or_default()
    }

    /// `zval_try_get_tmp_string`. While an exception is pending an object's
    /// __toString() is not called, and an array has no string; its warning
    /// is printed, unless a user handler takes it: zend_call_function calls
    /// nothing then, and zend_error leaves it at that.
    fn try_get_string(&mut self, host: &mut dyn Host, v: &Value) -> Option<PhpStr> {
        let v = deref(v);
        let was = self.0.is_some();
        if was && matches!(v, Value::Object(_) | Value::Closure(_)) {
            return None;
        }
        if was
            && matches!(v, Value::Array(_))
            && host.user_error_handler_mask() & crate::E_WARNING != 0
        {
            return None;
        }
        match entry_str(host, &v) {
            Ok(_) if was && matches!(v, Value::Array(_)) => None,
            Ok(b) => Some(b),
            Err(t) => {
                self.raise(host, t);
                None
            }
        }
    }

    fn compile(&mut self, host: &mut dyn Host, fname: &str, pat: &[u8]) -> Option<Rc<Regex>> {
        compile_warn(host, fname, pat).unwrap_or_else(|t| {
            self.raise(host, t);
            None
        })
    }

    fn finish(self, v: Value) -> Result<Value, Thrown> {
        match self.0 {
            None => Ok(v),
            Some(t) => Err(t),
        }
    }
}

// ---------------------------------------------------------------------------
// preg_replace
// ---------------------------------------------------------------------------

/// php_pcre_replace: one pattern and its replacement. `None` is a compile or
/// match failure.
#[allow(clippy::too_many_arguments)]
fn replace_one(
    host: &mut dyn Host,
    fname: &str,
    pat: &[u8],
    rep: &[u8],
    subject: &PhpStr,
    limit: i64,
    count: &mut usize,
    pending: &mut Pending,
) -> Option<PhpStr> {
    if pending.0.is_some() {
        return None;
    }
    let re = pending.compile(host, fname, pat)?;
    replace_driver(&re, subject, limit, count, |ov, out| {
        expand(rep, |g| group_bytes(ov, subject, g).unwrap_or(b""), out);
        true
    })
}

/// php_replace_in_subject: every pattern with its replacement, in sequence.
/// A pattern beyond the replacements' end has "".
#[allow(clippy::too_many_arguments)]
fn replace_subject(
    host: &mut dyn Host,
    fname: &str,
    pats: &StrOrArray,
    reps: &StrOrArray,
    subject: PhpStr,
    limit: i64,
    count: &mut usize,
    pending: &mut Pending,
) -> Option<PhpStr> {
    let mut cur = subject;
    match (pats, reps) {
        (StrOrArray::Str(p), StrOrArray::Str(r)) => {
            cur = replace_one(host, fname, p, r, &cur, limit, count, pending)?;
        }
        // (preg_replace_common has refused this.)
        (StrOrArray::Str(_), StrOrArray::Array(_)) => {}
        (StrOrArray::Array(ps), StrOrArray::Str(r)) => {
            for p in ps.values() {
                let p = pending.get_string(host, p);
                cur = replace_one(host, fname, &p, r, &cur, limit, count, pending)?;
            }
        }
        (StrOrArray::Array(ps), StrOrArray::Array(rs)) => {
            let mut rs = rs.values();
            for p in ps.values() {
                let p = pending.get_string(host, p);
                let r = match rs.next() {
                    Some(r) => pending.get_string(host, r),
                    None => PhpStr::default(),
                };
                cur = replace_one(host, fname, &p, &r, &cur, limit, count, pending)?;
            }
        }
    }
    Some(cur)
}

/// _preg_replace_common: preg_replace, or preg_filter (`filter`), which keeps
/// only the subjects something was replaced in. A subject whose replacement
/// fails is left out of an array result, and makes a string result null.
fn preg_replace_common(
    host: &mut dyn Host,
    args: &[Value],
    fname: &str,
    filter: bool,
) -> Result<Value, Thrown> {
    let pats = StrOrArray::of(&args[0]);
    let reps = StrOrArray::of(&args[1]);
    if matches!((&pats, &reps), (StrOrArray::Str(_), StrOrArray::Array(_))) {
        return Err(Thrown::type_error(format!(
            "{fname}(): Argument #1 ($pattern) must be of type array when argument #2 ($replacement) is an array, string given"
        )));
    }
    let limit = int_arg(args, 3, -1);
    let mut count = 0usize;
    let mut pending = Pending::default();

    let result = match StrOrArray::of(&args[2]) {
        StrOrArray::Array(subjects) => {
            // subject is an array: return an array with the same keys.
            let mut out = PhpArray::new();
            for (k, sv) in subjects.iter() {
                let before = count;
                let sb = pending.get_string(host, sv);
                let r = replace_subject(
                    host,
                    fname,
                    &pats,
                    &reps,
                    sb,
                    limit,
                    &mut count,
                    &mut pending,
                );
                if let Some(r) = r {
                    if !filter || count > before {
                        out.insert(k.clone(), Value::Str(r));
                    }
                }
            }
            Value::Array(out)
        }
        StrOrArray::Str(sb) => {
            match replace_subject(
                host,
                fname,
                &pats,
                &reps,
                sb,
                limit,
                &mut count,
                &mut pending,
            ) {
                Some(r) if !filter || count > 0 => Value::Str(r),
                _ => Value::Null,
            }
        }
    };

    write_ref(host, args.get(4), Value::Int(count as i64))?;
    pending.finish(result)
}

fn fn_preg_replace(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    preg_replace_common(host, args, "preg_replace", false)
}

fn fn_preg_filter(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    preg_replace_common(host, args, "preg_filter", true)
}

// ---------------------------------------------------------------------------
// preg_replace_callback
// ---------------------------------------------------------------------------

/// The callback and what every call of one function shares.
struct Callback<'a> {
    fname: &'a str,
    cb: Value,
    limit: i64,
    flags: i64,
}

impl Callback<'_> {
    /// php_pcre_replace_func: `None` is a compile or match failure, or an
    /// exception.
    fn one(
        &self,
        host: &mut dyn Host,
        pat: &[u8],
        subject: &PhpStr,
        count: &mut usize,
        pending: &mut Pending,
    ) -> Option<PhpStr> {
        let offset_capture = self.flags & PREG_OFFSET_CAPTURE != 0;
        let unmatched_null = self.flags & PREG_UNMATCHED_AS_NULL != 0;
        let re = pending.compile(host, self.fname, pat)?;
        let names = re.names();
        // preg_do_repl_func
        replace_driver(&re, subject, self.limit, count, |ov, out| {
            // zend_call_function calls nothing while an exception is pending.
            if pending.0.is_some() {
                return false;
            }
            let m = build_match(ov, subject, names, offset_capture, unmatched_null);
            match host.call_callable(&self.cb, &[Value::Array(m)]) {
                Ok(v) => match pending.try_get_string(host, &v) {
                    Some(b) => {
                        out.extend_from_slice(&b);
                        true
                    }
                    None => false,
                },
                Err(t) => {
                    pending.raise(host, t);
                    false
                }
            }
        })
    }

    /// php_replace_in_subject_func.
    fn in_subject(
        &self,
        host: &mut dyn Host,
        pats: &StrOrArray,
        subject: PhpStr,
        count: &mut usize,
        pending: &mut Pending,
    ) -> Option<PhpStr> {
        match pats {
            StrOrArray::Str(p) => self.one(host, p, &subject, count, pending),
            StrOrArray::Array(ps) => {
                let mut cur = subject;
                for p in ps.values() {
                    let Some(p) = pending.try_get_string(host, p) else {
                        break;
                    };
                    cur = self.one(host, &p, &cur, count, pending)?;
                }
                Some(cur)
            }
        }
    }

    /// php_preg_replace_func_impl: a failing array entry is left out of the
    /// result; a failing string subject is null.
    fn replace(
        &self,
        host: &mut dyn Host,
        pats: &StrOrArray,
        subject: Value,
        count: &mut usize,
    ) -> (Value, Pending) {
        let mut pending = Pending::default();
        let v = match StrOrArray::of(&subject) {
            StrOrArray::Str(s) => self
                .in_subject(host, pats, s, count, &mut pending)
                .map_or(Value::Null, Value::Str),
            StrOrArray::Array(subjects) => {
                let mut out = PhpArray::new();
                for (k, sv) in subjects.iter() {
                    let Some(s) = pending.try_get_string(host, sv) else {
                        break;
                    };
                    if let Some(r) = self.in_subject(host, pats, s, count, &mut pending) {
                        out.insert(k.clone(), Value::Str(r));
                    }
                }
                Value::Array(out)
            }
        };
        (v, pending)
    }
}

fn fn_preg_replace_callback(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let cb = Callback {
        fname: "preg_replace_callback",
        cb: deref(&args[1]),
        limit: int_arg(args, 3, -1),
        flags: int_arg(args, 5, 0),
    };
    let mut count = 0usize;
    let pats = StrOrArray::of(&args[0]);
    let (result, pending) = cb.replace(host, &pats, deref(&args[2]), &mut count);
    write_ref(host, args.get(4), Value::Int(count as i64))?;
    pending.finish(result)
}

/// `preg_replace_callback_array($pattern, $subject, $limit, &$count, $flags)`:
/// each `pattern => callback` pair is applied in turn to the whole subject.
fn fn_preg_replace_callback_array(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let map = crate::zend::zpp::array_param(host, args, 0, "preg_replace_callback_array")?;
    let limit = int_arg(args, 2, -1);
    let flags = int_arg(args, 4, 0);
    let mut count = 0usize;
    let mut cur = match deref(&args[1]) {
        Value::Array(a) => Value::Array(a),
        other => Value::Str(conv::to_str(&other)),
    };
    for (k, cb) in map.iter() {
        let ArrayKey::Str(pat) = k else {
            return Err(Thrown::type_error(
                "preg_replace_callback_array(): Argument #1 ($pattern) must contain only string patterns as keys",
            ));
        };
        let cb = Callback {
            fname: "preg_replace_callback_array",
            cb: deref(cb),
            limit,
            flags,
        };
        if !host.is_callable_value(&cb.cb) {
            return Err(Thrown::type_error("preg_replace_callback_array(): Argument #1 ($pattern) must contain only valid callbacks"));
        }
        let pat = StrOrArray::Str(pat.clone());
        let (v, pending) = cb.replace(host, &pat, cur, &mut count);
        cur = pending.finish(v)?;
        if matches!(cur, Value::Null) {
            return Ok(Value::Null);
        }
    }
    write_ref(host, args.get(3), Value::Int(count as i64))?;
    Ok(cur)
}

fn fn_preg_last_error(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(LAST_ERROR.with(|c| c.get())))
}

fn fn_preg_last_error_msg(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let msg = match LAST_ERROR.with(|c| c.get()) {
        PREG_NO_ERROR => "No error",
        PREG_INTERNAL_ERROR => "Internal error",
        PREG_BAD_UTF8_ERROR => "Malformed UTF-8 characters, possibly incorrectly encoded",
        PREG_BAD_UTF8_OFFSET_ERROR => {
            "The offset did not correspond to the beginning of a valid UTF-8 code point"
        }
        PREG_BACKTRACK_LIMIT_ERROR => "Backtrack limit exhausted",
        PREG_RECURSION_LIMIT_ERROR => "Recursion limit exhausted",
        PREG_JIT_STACKLIMIT_ERROR => "JIT stack limit exhausted",
        _ => "Unknown error",
    };
    Ok(Value::str(msg))
}

// ---------------------------------------------------------------------------
// preg_split
// ---------------------------------------------------------------------------

fn fn_preg_split(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(re) = compile_warn(
        host,
        "preg_split",
        &conv::to_str(&args[0]),
    )?
    else {
        return Ok(Value::Bool(false));
    };
    let subject = conv::to_str(&args[1]);
    let flags = int_arg(args, 3, 0);
    let no_empty = flags & PREG_SPLIT_NO_EMPTY != 0;
    let delim_capture = flags & PREG_SPLIT_DELIM_CAPTURE != 0;
    let offset_capture = flags & PREG_SPLIT_OFFSET_CAPTURE != 0;
    // php_pcre_split_impl: -1 and 0 mean no limit; any other limit below 2
    // returns the whole subject. Pieces left out by NO_EMPTY don't count.
    let mut limit = match int_arg(args, 2, -1) {
        0 => -1,
        l => l,
    };

    let mut out = PhpArray::new();
    // One piece; `None` offsets are an unset group's (offset -1).
    let push = |out: &mut PhpArray, piece: &[u8], off: Option<usize>| {
        let v = Value::str(piece);
        out.push(if offset_capture {
            pair(v, off.map_or(-1, |o| o as i64))
        } else {
            v
        });
    };

    let mut last = 0usize; // end of the last match: where the next piece starts
    if limit == -1 || limit > 1 {
        for m in re.matches(&subject, 0) {
            let Ok(ov) = m.map_err(set_exec_error) else {
                return Ok(Value::Bool(false));
            };
            let (s, e) = ov[0].unwrap();
            if e < s {
                // \K in a lookahead made the match end before it starts.
                set_last_error(PREG_INTERNAL_ERROR);
                return Ok(Value::Bool(false));
            }
            if !no_empty || s != last {
                push(&mut out, &subject[last..s], Some(last));
                if limit != -1 {
                    limit -= 1;
                }
            }
            if delim_capture {
                for g in ov.iter().take(last_participating(&ov) + 1).skip(1) {
                    match *g {
                        Some((gs, ge)) if !no_empty || gs != ge => {
                            push(&mut out, &subject[gs..ge], Some(gs))
                        }
                        None if !no_empty => push(&mut out, b"", None),
                        _ => {}
                    }
                }
            }
            last = e;
            if limit != -1 && limit <= 1 {
                break;
            }
        }
    }
    if !no_empty || last < subject.len() {
        push(&mut out, &subject[last..], Some(last));
    }

    Ok(Value::Array(out))
}

// ---------------------------------------------------------------------------
// preg_quote
// ---------------------------------------------------------------------------

/// Escape the PCRE metacharacters (and an optional delimiter). NUL becomes the
/// literal escape `\000`; every metacharacter is prefixed with a backslash.
fn fn_preg_quote(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let s = conv::to_str(&args[0]);
    // delimiter: first byte of the second argument, if any.
    let delim = args
        .get(1)
        .and_then(|d| conv::to_str(d).first().copied());
    let mut out = Vec::with_capacity(s.len() + s.len() / 2);
    for &b in &s {
        match b {
            0 => out.extend_from_slice(b"\\000"),
            b'.' | b'\\' | b'+' | b'*' | b'?' | b'[' | b'^' | b']' | b'$' | b'(' | b')' | b'{'
            | b'}' | b'=' | b'!' | b'<' | b'>' | b'|' | b':' | b'-' | b'#' => {
                out.push(b'\\');
                out.push(b);
            }
            other => {
                if Some(other) == delim {
                    out.push(b'\\');
                }
                out.push(other);
            }
        }
    }
    Ok(Value::str(out))
}

// ---------------------------------------------------------------------------
// preg_grep
// ---------------------------------------------------------------------------

fn fn_preg_grep(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(re) = compile_warn(
        host,
        "preg_grep",
        &conv::to_str(&args[0]),
    )?
    else {
        return Ok(Value::Bool(false));
    };
    let Value::Array(input) = deref(&args[1]) else {
        return Err(Thrown::type_error(
            "preg_grep(): Argument #2 ($array) must be of type array",
        ));
    };
    let invert = int_arg(args, 2, 0) & PREG_GREP_INVERT != 0;
    let mut out = PhpArray::new();
    for (k, v) in input.iter() {
        let b = entry_str(host, v)?;
        // A match error stops the scan (php_pcre_grep_impl).
        let Ok(found) = find_at(&re, &b, 0) else {
            break;
        };
        let matched = found.is_some();
        if matched != invert {
            out.insert(k.clone(), v.clone());
        }
    }
    // An error, also one of a preg call in an entry's __toString().
    if LAST_ERROR.with(|c| c.get()) != PREG_NO_ERROR {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Array(out))
}

// ---------------------------------------------------------------------------
// registration + constants
// ---------------------------------------------------------------------------

/// The pcre extension's constants, for the registry's `constants()`. The `PCRE_*`
/// ones describe the linked PCRE2 as php_pcre.c does: `PCRE_VERSION` from
/// pcre2_config at run time, MAJOR/MINOR from the header.
pub fn preg_constants() -> Vec<(&'static str, Value)> {
    vec![
        ("PREG_PATTERN_ORDER", Value::Int(PREG_PATTERN_ORDER)),
        ("PREG_SET_ORDER", Value::Int(PREG_SET_ORDER)),
        ("PREG_OFFSET_CAPTURE", Value::Int(PREG_OFFSET_CAPTURE)),
        ("PREG_SPLIT_NO_EMPTY", Value::Int(PREG_SPLIT_NO_EMPTY)),
        (
            "PREG_SPLIT_DELIM_CAPTURE",
            Value::Int(PREG_SPLIT_DELIM_CAPTURE),
        ),
        (
            "PREG_SPLIT_OFFSET_CAPTURE",
            Value::Int(PREG_SPLIT_OFFSET_CAPTURE),
        ),
        ("PREG_UNMATCHED_AS_NULL", Value::Int(PREG_UNMATCHED_AS_NULL)),
        ("PREG_GREP_INVERT", Value::Int(PREG_GREP_INVERT)),
        ("PREG_NO_ERROR", Value::Int(PREG_NO_ERROR)),
        ("PREG_INTERNAL_ERROR", Value::Int(PREG_INTERNAL_ERROR)),
        (
            "PREG_BACKTRACK_LIMIT_ERROR",
            Value::Int(PREG_BACKTRACK_LIMIT_ERROR),
        ),
        (
            "PREG_RECURSION_LIMIT_ERROR",
            Value::Int(PREG_RECURSION_LIMIT_ERROR),
        ),
        ("PREG_BAD_UTF8_ERROR", Value::Int(PREG_BAD_UTF8_ERROR)),
        (
            "PREG_BAD_UTF8_OFFSET_ERROR",
            Value::Int(PREG_BAD_UTF8_OFFSET_ERROR),
        ),
        (
            "PREG_JIT_STACKLIMIT_ERROR",
            Value::Int(PREG_JIT_STACKLIMIT_ERROR),
        ),
        ("PCRE_VERSION", Value::str(pcre::version())),
        ("PCRE_VERSION_MAJOR", Value::Int(pcre::MAJOR)),
        ("PCRE_VERSION_MINOR", Value::Int(pcre::MINOR)),
        ("PCRE_JIT_SUPPORT", Value::Bool(pcre::jit_supported())),
    ]
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("preg_match", fn_preg_match),
            ("preg_match_all", fn_preg_match_all),
            ("preg_replace", fn_preg_replace),
            ("preg_filter", fn_preg_filter),
            ("preg_replace_callback", fn_preg_replace_callback),
            (
                "preg_replace_callback_array",
                fn_preg_replace_callback_array,
            ),
            ("preg_last_error", fn_preg_last_error),
            ("preg_last_error_msg", fn_preg_last_error_msg),
            ("preg_split", fn_preg_split),
            ("preg_quote", fn_preg_quote),
            ("preg_grep", fn_preg_grep),
        ],
    );
}

#[cfg(test)]
mod tests;
