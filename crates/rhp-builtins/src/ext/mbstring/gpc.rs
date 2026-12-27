//! Request input in other encodings (mb_gpc.c): mb_parse_str() and the
//! encoding of multipart parts under mbstring.encoding_translation.

use super::settings::{encoding_translation, ini, strict_detection};
use super::*;
use crate::main::php_variables::{register_variable_ex, url_decode};

/// php_mb_encoding_handler_info_t.
struct Info<'a> {
    separators: &'a [u8],
    /// The target is `$_COOKIE`, where the first of two equal names wins.
    cookie: bool,
    max_vars: i64,
    to: Enc,
    from: Vec<Enc>,
}

/// What [`encoding_handler`] made of the input.
struct Handled {
    vars: PhpArray,
    /// The encoding the input was in; None when nothing was parsed.
    detected: Option<Enc>,
    /// max_input_vars was exceeded.
    exceeded: bool,
    /// None of several encodings fits.
    undetected: bool,
}

/// _php_mb_encoding_handler_ex.
fn encoding_handler(info: &Info, data: &[u8]) -> Handled {
    let mut out = Handled {
        vars: PhpArray::new(),
        detected: None,
        exceeded: false,
        undetected: false,
    };
    let data = c_str(data);
    if data.is_empty() {
        return out;
    }
    let is_sep = |b: &u8| info.separators.contains(b);
    // val_list and len_list, a pointer or length for every name and value.
    let num = 2 * (1 + data.iter().filter(|b| is_sep(b)).count());
    if !rhp_values::mem::reserve_safe(num, 8, 0) {
        return out;
    }
    let vars: Vec<(Vec<u8>, Vec<u8>)> = data
        .split(is_sep)
        .filter(|v| !v.is_empty())
        .map(|var| match var.iter().position(|&b| b == b'=') {
            Some(p) => (url_decode(&var[..p]), url_decode(&var[p + 1..])),
            None => (url_decode(var), Vec::new()),
        })
        .collect();
    if vars.len() as i64 > info.max_vars {
        out.exceeded = true;
        return out;
    }
    let pass = encodings::pass();
    let from = match info.from[..] {
        [] => pass,
        [one] => one,
        _ => {
            let strings: Vec<&[u8]> = vars.iter().flat_map(|(n, v)| [&n[..], &v[..]]).collect();
            guess_encoding(&strings, &info.from, strict_detection(), false).unwrap_or_else(|| {
                out.undetected = true;
                pass
            })
        }
    };
    for (name, value) in vars {
        let (name, value) = if from != pass && info.to != pass {
            (
                convert_ex(&name, info.to, from),
                convert_ex(&value, info.to, from),
            )
        } else {
            (name, value)
        };
        register_variable_ex(&mut out.vars, &name, value, info.cookie);
        if has_oom() {
            return out;
        }
    }
    out.detected = Some(from);
    out
}

fn max_input_vars() -> i64 {
    crate::main::ini::c_atol(&ini(b"max_input_vars").unwrap_or_default())
}

/// `mb_parse_str(string $string, &$result)`.
pub(super) fn fn_mb_parse_str(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_parse_str";
    let s = str_arg(host, args, 0, f)?;
    let Some(Value::Ref(result)) = args.get(1) else {
        return Ok(Value::Bool(true));
    };
    // zend_try_array_init empties the result first.
    let old = std::mem::replace(&mut *result.borrow_mut(), Value::Array(PhpArray::new()));
    rhp_values::gc::possible_root(&old);
    drop(old);
    let max_vars = max_input_vars();
    let separators = ini(b"arg_separator.input").unwrap_or_default();
    let mut out = encoding_handler(
        &Info {
            separators: &separators,
            cookie: false,
            max_vars,
            to: internal(),
            from: st(|s| s.http_input_list.clone()),
        },
        &s,
    );
    if out.exceeded {
        warn(
            host,
            f,
            &format!("Input variables exceeded {max_vars}. To increase the limit change max_input_vars in php.ini."),
        )?;
    }
    if out.undetected {
        warn(host, f, "Unable to detect encoding")?;
    }
    // sapi_module.input_filter(PARSE_STRING)
    crate::ext::filter::apply_default_filter_strings(host, &mut out.vars);
    *result.borrow_mut() = Value::Array(out.vars);
    st(|s| s.http_input_identify = out.detected);
    Ok(Value::Bool(out.detected.is_some()))
}

/// The request input [`treat_data`] parses.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    Get,
    Post,
    Cookie,
    /// parse_str().
    Str,
}

/// mbstr_treat_data / php_mb_post_handler: `$_GET`, `$_POST` (urlencoded)
/// or `$_COOKIE`, or parse_str()'s string, with names and values converted
/// to the internal encoding, and whether max_input_vars was exceeded (then
/// nothing is kept). None
/// without mbstring.encoding_translation: php_default_treat_data and
/// php_std_post_handler parse it.
pub(crate) fn treat_data(
    kind: Input,
    data: &[u8],
    separators: &[u8],
    max_vars: i64,
) -> Option<(PhpArray, bool)> {
    if !encoding_translation() {
        return None;
    }
    if kind != Input::Post {
        // mbstr_treat_data returns early, keeping what was identified last.
        if kind != Input::Str && c_str(data).is_empty() {
            return Some((PhpArray::new(), false));
        }
        st(|s| s.illegalchars = 0);
    }
    let illegal = st(|s| s.illegalchars);
    let out = encoding_handler(
        &Info {
            separators: match kind {
                Input::Get | Input::Str => separators,
                Input::Post => b"&",
                Input::Cookie => b";",
            },
            cookie: kind == Input::Cookie,
            max_vars,
            to: ini_internal_encoding(),
            from: st(|s| s.http_input_list.clone()),
        },
        data,
    );
    st(|s| {
        if kind != Input::Str {
            // The request's input is parsed before RINIT, which clears it.
            s.illegalchars = illegal;
        }
        s.http_input_identify = out.detected;
        match kind {
            Input::Get => s.identify_get = out.detected,
            Input::Post => s.identify_post = out.detected,
            Input::Cookie => s.identify_cookie = out.detected,
            Input::Str => s.identify_string = out.detected,
        }
    });
    Some((out.vars, out.exceeded))
}

/// An encoding rfc1867 detected for a multipart part
/// (mbstring.encoding_translation, php_rfc1867_set_multibyte_callbacks).
#[derive(Clone, Copy)]
pub(crate) struct GpcEnc(Enc);

impl GpcEnc {
    /// php_mb_mbchar_bytes: the length of the character starting with `b`.
    pub(crate) fn char_bytes(self, b: u8) -> usize {
        if let Some(t) = self.0.mblen_table() {
            t[b as usize] as usize
        } else if self.0.flag() & mbfl::ENCTYPE_WCS2 != 0 {
            2
        } else if self.0.flag() & mbfl::ENCTYPE_WCS4 != 0 {
            4
        } else {
            1
        }
    }

    /// zend_multibyte_encoding_converter to the internal encoding.
    pub(crate) fn into_internal(self, s: &[u8]) -> Vec<u8> {
        convert_script(s, ini_internal_encoding(), self.0)
    }
}

/// php_mb_zend_encoding_detector over the http input list
/// (php_mb_gpc_get_detect_order). mb_http_input() does not tell of it:
/// rfc1867.c never calls php_mb_gpc_set_input_encoding.
pub(crate) fn gpc_detect(line: &[u8]) -> Option<GpcEnc> {
    let list = st(|s| s.http_input_list.clone());
    detect_script_encoding(line, &list).map(GpcEnc)
}
