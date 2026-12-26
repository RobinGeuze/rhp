//! mbstring's module globals (MBSTRG) and what sets them: the ini
//! directives' handlers, MINIT/RINIT, and the functions that read or change
//! the settings (mb_language, mb_detect_order, mb_http_input, ...).

use super::*;
use rhp_mbfl_sys::{lang, no, Language};

/// The module globals php's functions read and set.
pub(super) struct State {
    /// `current_internal_encoding`.
    pub(super) internal: Enc,
    /// `current_filter_illegal_mode`.
    pub(super) illegal_mode: u32,
    /// `current_filter_illegal_substchar`.
    pub(super) substchar: u32,
    /// `illegalchars`: unconvertible characters seen this request.
    pub(super) illegalchars: usize,
    /// `last_used_encoding_name` / `last_used_encoding`.
    pub(super) last_used: Option<(Vec<u8>, Enc)>,
    /// `language`.
    language: i32,
    /// The language `default_detect_order_list` is of (a refused
    /// mbstring.language resets `language` only).
    detect_language: i32,
    /// `detect_order_list`: mbstring.detect_order, None without one.
    detect_order_list: Option<Vec<Enc>>,
    /// `current_detect_order_list`.
    pub(super) detect_order: Vec<Enc>,
    /// `http_input_list`.
    pub(super) http_input_list: Vec<Enc>,
    /// `http_input_identify`: the encoding the last input parsed was in.
    pub(super) http_input_identify: Option<Enc>,
    /// `http_input_identify_{get,post,cookie,string}`.
    pub(super) identify_get: Option<Enc>,
    pub(super) identify_post: Option<Enc>,
    pub(super) identify_cookie: Option<Enc>,
    pub(super) identify_string: Option<Enc>,
    /// `all_encodings_list`: the array `mb_list_encodings()` returns, kept
    /// so passing it back can be recognised.
    pub(super) all_encodings: Option<PhpArray>,
    /// `MBSTRG(internal_encoding)`: the ini's internal encoding (also
    /// Zend's, for zend.multibyte).
    ini_internal: Enc,
    /// `internal_encoding_set` / `http_output_set` / `http_input_set`: the
    /// setting has a value of its own, which the generic directives
    /// (internal_encoding, output_encoding, input_encoding) don't change.
    internal_encoding_set: bool,
    http_output_set: bool,
    http_input_set: bool,
    /// `current_http_output_encoding`.
    pub(super) http_output: Enc,
    /// `http_output_conv_mimetypes`.
    conv_mimetypes: Option<Rc<crate::ext::pcre::Pattern>>,
    /// `outconv_enabled`: mb_output_handler converts this request's output.
    pub(super) outconv: bool,
    /// `outconv_state`: the decoder's state between output chunks.
    pub(super) outconv_state: u32,
}

impl State {
    /// PHP_GINIT.
    fn new() -> State {
        State {
            internal: encodings::utf8(),
            illegal_mode: illegal_mode::CHAR,
            substchar: b'?' as u32,
            illegalchars: 0,
            last_used: None,
            language: lang::NEUTRAL,
            detect_language: lang::NEUTRAL,
            detect_order_list: None,
            detect_order: default_list(lang::NEUTRAL),
            http_input_list: Vec::new(),
            http_input_identify: None,
            identify_get: None,
            identify_post: None,
            identify_cookie: None,
            identify_string: None,
            all_encodings: None,
            ini_internal: encodings::utf8(),
            internal_encoding_set: false,
            http_output_set: false,
            http_input_set: false,
            http_output: encodings::pass(),
            conv_mimetypes: None,
            outconv: false,
            outconv_state: 0,
        }
    }
}

thread_local! {
    /// None until something needs it: the ini directives are read then.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub(super) fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    if STATE.with(|s| s.borrow().is_none()) {
        load(&mut Vec::new());
    }
    raw(f)
}

/// [`st`] while the directives are being applied.
fn raw<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(s.borrow_mut().get_or_insert_with(State::new)))
}

/// RSHUTDOWN: the next request reads its settings again.
pub(crate) fn reset_state() {
    STATE.with(|s| *s.borrow_mut() = None);
    mbregex::reset();
}

pub(super) fn internal() -> Enc {
    st(|s| s.internal)
}

/// `MBSTRG(internal_encoding)`: the internal encoding the ini settings
/// give (what zend.multibyte converts scripts to).
pub(crate) fn ini_internal_encoding() -> Enc {
    st(|s| s.ini_internal)
}

pub(super) fn illegal_settings() -> (u32, u32) {
    st(|s| (s.illegal_mode, s.substchar))
}

/// php_mb_default_identify_list: what "auto" expands to for a language.
fn default_list(language: i32) -> Vec<Enc> {
    let list: &[i32] = match language {
        lang::JAPANESE => &[no::ASCII, no::JIS, no::UTF8, no::EUC_JP, no::SJIS],
        lang::KOREAN => &[no::ASCII, no::UTF8, no::EUC_KR, no::UHC],
        lang::TRADITIONAL_CHINESE => &[no::ASCII, no::UTF8, no::EUC_TW, no::BIG5],
        lang::SIMPLIFIED_CHINESE => &[no::ASCII, no::UTF8, no::EUC_CN, no::CP936, no::GB18030_2022],
        lang::RUSSIAN => &[no::ASCII, no::UTF8, no::KOI8R, no::CP1251, no::CP866],
        lang::ARMENIAN => &[no::ASCII, no::UTF8, no::ARMSCII8],
        lang::TURKISH => &[no::ASCII, no::UTF8, no::CP1254, no::ISO8859_9],
        lang::UKRAINIAN => &[no::ASCII, no::UTF8, no::KOI8U],
        _ => &[no::ASCII, no::UTF8],
    };
    list.iter().filter_map(|&n| Encoding::by_no(n)).collect()
}

/// `default_detect_order_list`, which "auto" expands to.
pub(super) fn default_detect_order() -> Vec<Enc> {
    default_list(raw(|s| s.detect_language))
}

/// `mbfl_no2language(MBSTRG(language))`.
pub(super) fn language() -> &'static Language {
    Language::by_no(st(|s| s.language)).expect("the language is one of libmbfl's")
}

// ---------------------------------------------------------------------------
// ini handlers
// ---------------------------------------------------------------------------

/// The diagnostics a handler raises: (level, message).
type Diags = Vec<(i64, String)>;

/// A directive's value (`None`: null).
pub(super) fn ini(name: &[u8]) -> Option<Vec<u8>> {
    crate::ini_value(name).flatten()
}

/// `MBSTRG(strict_detection)`: the mbstring.strict_detection ini value.
pub(super) fn strict_detection() -> bool {
    ini(b"mbstring.strict_detection").is_some_and(|v| crate::main::ini::ini_parse_bool(&v))
}

/// `MBSTRG(encoding_translation)`.
pub(super) fn encoding_translation() -> bool {
    ini(b"mbstring.encoding_translation").is_some_and(|v| crate::main::ini::ini_parse_bool(&v))
}

/// php_get_internal_encoding / php_get_input_encoding /
/// php_get_output_encoding (main.c): the directive, else default_charset,
/// else UTF-8. C strings: they end at the first NUL.
fn php_encoding(name: &[u8]) -> Vec<u8> {
    [ini(name), ini(b"default_charset")]
        .into_iter()
        .flatten()
        .map(|v| c_str(&v).to_vec())
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| b"UTF-8".to_vec())
}

/// The directives with a handler, in registration order.
const DIRECTIVES: [&[u8]; 7] = [
    b"mbstring.language",
    b"mbstring.detect_order",
    b"mbstring.http_input",
    b"mbstring.http_output",
    b"mbstring.internal_encoding",
    b"mbstring.substitute_character",
    b"mbstring.http_output_conv_mimetypes",
];

/// Applies every directive (MINIT's REGISTER_INI_ENTRIES and the hook it
/// calls), then RINIT. A value its handler refuses is replaced by the
/// default, as zend_register_ini_entries does.
fn load(d: &mut Diags) {
    STATE.with(|s| *s.borrow_mut() = Some(State::new()));
    for name in DIRECTIVES {
        if !on_modify(name, ini(name).as_deref(), false, d) {
            let key = String::from_utf8_lossy(name).into_owned();
            crate::main::ini::ini_changed();
            crate::main::ini::INI.with(|m| m.borrow_mut().remove(&key));
            crate::main::ini::INI_STARTUP.with(|m| m.borrow_mut().remove(&key));
            on_modify(name, ini(name).as_deref(), false, d);
        }
    }
    changed_hook(d);
    populate_detect_order();
}

/// mbstring's MINIT as far as the ini goes: the directives' handlers, then
/// mbstring_internal_encoding_changed_hook, then
/// zend_multibyte_set_functions re-reading zend.script_encoding. Returns
/// the diagnostics they raise.
pub(crate) fn startup() -> Vec<(i64, String)> {
    let mut d = Vec::new();
    load(&mut d);
    if crate::zend::multibyte::enabled() {
        if let Some(v) = ini(b"zend.script_encoding") {
            if let Err(item) = parse_encoding_list_raw(&v) {
                invalid_list(&item, &mut d);
            }
        }
    }
    d
}

/// The handler of an mbstring.* directive set at run time to `v` (None:
/// null), before the value is stored: the diagnostics it raises and
/// whether it accepts the value. None for a directive without one.
pub(crate) fn ini_on_modify(name: &[u8], v: Option<&[u8]>) -> Option<(Vec<(i64, String)>, bool)> {
    if !DIRECTIVES.contains(&name) {
        return None;
    }
    st(|_| ());
    let mut d = Vec::new();
    let ok = on_modify(name, v, true, &mut d);
    Some((d, ok))
}

/// mbstring_internal_encoding_changed_hook at runtime: internal_encoding,
/// input_encoding, output_encoding or default_charset changed (`ini_set`),
/// or mbstring.internal_encoding did. The handlers' diagnostics.
pub(crate) fn ini_changed(name: &[u8]) -> Vec<(i64, String)> {
    if let Some((d, _)) = ini_on_modify(name, ini(name).as_deref()) {
        return d;
    }
    let mut d = Vec::new();
    if matches!(
        name,
        b"internal_encoding" | b"input_encoding" | b"output_encoding" | b"default_charset"
    ) {
        st(|_| ());
        changed_hook(&mut d);
    }
    d
}

/// mbstring_internal_encoding_changed_hook.
fn changed_hook(d: &mut Diags) {
    let (internal, output, input) =
        raw(|s| (s.internal_encoding_set, s.http_output_set, s.http_input_set));
    if !internal {
        internal_encoding_set(&php_encoding(b"internal_encoding"), d);
    }
    if !output {
        http_output_set(&php_encoding(b"output_encoding"));
    }
    if !input {
        http_input_set(&php_encoding(b"input_encoding"), d);
    }
}

fn deprecated_ini(d: &mut Diags, name: &str) {
    d.push((
        crate::E_DEPRECATED,
        format!("Use of mbstring.{name} is deprecated"),
    ));
}

/// php_mb_parse_encoding_list's warning for a directive.
fn invalid_list(item: &[u8], d: &mut Diags) {
    d.push((crate::E_WARNING, invalid_encoding_text(item)));
}

/// What php says about `item` of an encoding list.
pub(super) fn invalid_encoding_text(item: &[u8]) -> String {
    let shown = String::from_utf8_lossy(c_str(item));
    format!("INI setting contains invalid encoding \"{shown}\"")
}

/// The OnUpdate_mbstring_* handlers; false when the value is refused.
fn on_modify(name: &[u8], v: Option<&[u8]>, runtime: bool, d: &mut Diags) -> bool {
    let given = v.filter(|v| !v.is_empty());
    match name {
        b"mbstring.language" => match Language::no_by_name(v.unwrap_or_default()) {
            Some(n) => raw(|s| {
                s.language = n;
                s.detect_language = n;
                true
            }),
            None => raw(|s| {
                s.language = lang::NEUTRAL;
                false
            }),
        },
        b"mbstring.detect_order" => {
            let Some(v) = v else {
                raw(|s| s.detect_order_list = None);
                return true;
            };
            match parse_encoding_list_raw(v) {
                Err(item) => {
                    invalid_list(&item, d);
                    false
                }
                Ok(list) if list.is_empty() => false,
                Ok(list) => {
                    raw(|s| s.detect_order_list = Some(list));
                    if runtime {
                        populate_detect_order();
                    }
                    true
                }
            }
        }
        b"mbstring.http_input" => {
            if v.is_some() {
                deprecated_ini(d, "http_input");
            }
            raw(|s| s.http_input_set = given.is_some());
            match given {
                Some(v) => http_input_set(v, d),
                None => {
                    http_input_set(&php_encoding(b"input_encoding"), d);
                    true
                }
            }
        }
        b"mbstring.http_output" => {
            if v.is_some() {
                deprecated_ini(d, "http_output");
            }
            raw(|s| s.http_output_set = given.is_some());
            match given {
                Some(v) => http_output_set(v),
                None => {
                    http_output_set(&php_encoding(b"output_encoding"));
                    true
                }
            }
        }
        b"mbstring.internal_encoding" => {
            if v.is_some() {
                deprecated_ini(d, "internal_encoding");
            }
            raw(|s| s.internal_encoding_set = given.is_some());
            match given {
                Some(v) => internal_encoding_set(v, d),
                None => internal_encoding_set(&php_encoding(b"internal_encoding"), d),
            }
            true
        }
        b"mbstring.substitute_character" => {
            substitute_character(v);
            true
        }
        b"mbstring.http_output_conv_mimetypes" => conv_mimetypes(v, d),
        _ => true,
    }
}

/// _php_mb_ini_mbstring_internal_encoding_set: an unknown name warns and
/// falls back to UTF-8.
fn internal_encoding_set(v: &[u8], d: &mut Diags) {
    let enc = Encoding::by_name(v)
        .filter(|_| !v.is_empty())
        .unwrap_or_else(|| {
            let shown = String::from_utf8_lossy(c_str(v));
            d.push((
                crate::E_WARNING,
                format!("Unknown encoding \"{shown}\" in ini setting"),
            ));
            encodings::utf8()
        });
    raw(|s| {
        s.ini_internal = enc;
        s.internal = enc;
    });
    mbregex::internal_encoding_set(v);
}

/// _php_mb_ini_mbstring_http_input_set.
fn http_input_set(v: &[u8], d: &mut Diags) -> bool {
    let list = if v == b"pass" {
        vec![encodings::pass()]
    } else {
        match parse_encoding_list_raw(v) {
            Err(item) => {
                invalid_list(&item, d);
                return false;
            }
            Ok(list) if list.is_empty() => return false,
            Ok(list) => list,
        }
    };
    raw(|s| s.http_input_list = list);
    true
}

/// _php_mb_ini_mbstring_http_output_set.
fn http_output_set(v: &[u8]) -> bool {
    match encoding_or_pass(v) {
        Some(enc) => {
            raw(|s| s.http_output = enc);
            true
        }
        None => false,
    }
}

/// OnUpdate_mbstring_substitute_character.
fn substitute_character(v: Option<&[u8]>) {
    let (mode, subst) = match v {
        None => (illegal_mode::CHAR, Some(b'?' as u32)),
        Some(v) if v.eq_ignore_ascii_case(b"none") => (illegal_mode::NONE, None),
        Some(v) if v.eq_ignore_ascii_case(b"long") => (illegal_mode::LONG, None),
        Some(v) if v.eq_ignore_ascii_case(b"entity") => (illegal_mode::ENTITY, None),
        Some(v) => (illegal_mode::CHAR, strtol_whole(v)),
    };
    raw(|s| {
        s.illegal_mode = mode;
        if let Some(c) = subst {
            s.substchar = c;
        }
    });
}

/// `strtol(v, &end, 0)` when it reads all of `v` (up to a NUL), as an int.
fn strtol_whole(v: &[u8]) -> Option<u32> {
    if v.is_empty() {
        return None;
    }
    let c = std::ffi::CString::new(c_str(v)).ok()?;
    let mut end = std::ptr::null_mut();
    // SAFETY: strtol reads the NUL-terminated string and points `end` into it.
    unsafe {
        let n = libc::strtol(c.as_ptr(), &mut end, 0);
        (*end == 0).then_some(n as u32)
    }
}

/// OnUpdate_mbstring_http_output_conv_mimetypes.
fn conv_mimetypes(v: Option<&[u8]>, d: &mut Diags) -> bool {
    const PCRE2_CASELESS: u32 = 8;
    let default: &[u8] = b"^(text/|application/xhtml\\+xml)";
    let pattern = crate::ext::standard::string::php_trim(v.unwrap_or(default), true, true);
    let re = if pattern.is_empty() {
        None
    } else {
        let pattern = String::from_utf8_lossy(c_str(pattern));
        match crate::ext::pcre::Pattern::new(&pattern, PCRE2_CASELESS) {
            Ok(re) => Some(Rc::new(re)),
            Err(e) => {
                let (msg, offset) = e.rsplit_once(" at offset ").unwrap_or((&e, "0"));
                d.push((
                    crate::E_WARNING,
                    format!("{pattern} (offset={offset}): {msg}"),
                ));
                return false;
            }
        }
    };
    raw(|s| s.conv_mimetypes = re);
    true
}

/// php_mb_populate_current_detect_order_list.
fn populate_detect_order() {
    let defaults = default_detect_order();
    raw(|s| s.detect_order = s.detect_order_list.clone().unwrap_or(defaults));
}

/// Whether mb_output_handler converts output of this MIME type
/// (mbstring.http_output_conv_mimetypes).
pub(super) fn converts_mimetype(mimetype: &[u8]) -> bool {
    st(|s| s.conv_mimetypes.clone()).is_some_and(|re| re.is_match(mimetype).unwrap_or(false))
}

// ---------------------------------------------------------------------------
// functions
// ---------------------------------------------------------------------------

/// The encodings' names as a list.
fn names(list: &[Enc]) -> Value {
    let mut a = PhpArray::new();
    for e in list {
        a.push(Value::str(e.name()));
    }
    Value::Array(a)
}

/// `mb_language(?string $language = null)`.
pub(super) fn fn_mb_language(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_language";
    let Some(name) = opt_str_arg(host, args, 0, f)? else {
        return Ok(Value::str(language().name()));
    };
    // zend_alter_ini_entry("mbstring.language").
    if !ini_on_modify(b"mbstring.language", Some(&name)).is_some_and(|(_, ok)| ok) {
        let text = ("must be a valid language, \"", &name[..], "\" given");
        return Err(value_error_naming(host, f, 0, text));
    }
    crate::main::ini::alter_ini_entry(host, b"mbstring.language", name, f)?;
    Ok(Value::Bool(true))
}

/// `mb_internal_encoding(?string $encoding = null)`.
pub(super) fn fn_mb_internal_encoding(
    host: &mut dyn Host,
    args: &[Value],
) -> Result<Value, Thrown> {
    let f = "mb_internal_encoding";
    let Some(name) = opt_str_arg(host, args, 0, f)? else {
        return Ok(Value::str(internal().name()));
    };
    let Some(enc) = Encoding::by_name(&name) else {
        return Err(invalid_encoding(host, f, &name));
    };
    st(|s| {
        s.internal = enc;
        s.internal_encoding_set = true;
    });
    Ok(Value::Bool(true))
}

/// "must be a valid encoding" for argument 1.
fn invalid_encoding(host: &mut dyn Host, f: &str, name: &[u8]) -> Thrown {
    let text = ("must be a valid encoding, \"", name, "\" given");
    value_error_naming(host, f, 0, text)
}

/// `mb_http_input(?string $type = null)`.
pub(super) fn fn_mb_http_input(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_http_input";
    let enc = match opt_str_arg(host, args, 0, f)?.as_deref() {
        None => st(|s| s.http_input_identify),
        Some(b"G" | b"g") => st(|s| s.identify_get),
        Some(b"P" | b"p") => st(|s| s.identify_post),
        Some(b"C" | b"c") => st(|s| s.identify_cookie),
        Some(b"S" | b"s") => st(|s| s.identify_string),
        Some(b"I" | b"i") => return Ok(names(&st(|s| s.http_input_list.clone()))),
        Some(b"L" | b"l") => {
            let list: Vec<&[u8]> = st(|s| {
                s.http_input_list
                    .iter()
                    .map(|e| e.name())
                    .collect::<Vec<_>>()
            });
            return Ok(if list.is_empty() {
                Value::Bool(false)
            } else {
                Value::str(list.join(&b","[..]))
            });
        }
        Some(_) => {
            return Err(value_error(
                f,
                0,
                "must be one of \"G\", \"P\", \"C\", \"S\", \"I\", or \"L\"",
            ))
        }
    };
    Ok(enc.map_or(Value::Bool(false), |e| Value::str(e.name())))
}

/// php_mb_get_encoding_or_pass.
fn encoding_or_pass(name: &[u8]) -> Option<Enc> {
    if name == b"pass" {
        return Some(encodings::pass());
    }
    Encoding::by_name_ex(name)
}

/// `mb_http_output`: the HTTP output encoding's name, or set it.
pub(super) fn fn_mb_http_output(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_http_output";
    let Some(name) = opt_str_arg(host, args, 0, f)? else {
        return Ok(Value::str(st(|s| s.http_output).name()));
    };
    if name.contains(&0) {
        return Err(value_error(f, 0, "must not contain any null bytes"));
    }
    let Some(enc) = encoding_or_pass(&name) else {
        return Err(invalid_encoding(host, f, &name));
    };
    st(|s| {
        s.http_output_set = true;
        s.http_output = enc;
    });
    Ok(Value::Bool(true))
}

/// `mb_detect_order(array|string|null $encoding = null)`.
pub(super) fn fn_mb_detect_order(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_detect_order";
    let Some((list, _)) = enc_list_arg(host, args, 0, f)? else {
        return Ok(names(&st(|s| s.detect_order.clone())));
    };
    if list.is_empty() {
        return Err(value_error(f, 0, "must specify at least one encoding"));
    }
    st(|s| s.detect_order = list);
    Ok(Value::Bool(true))
}

/// `mb_preferred_mime_name(string $encoding)`.
pub(super) fn fn_mb_preferred_mime_name(
    host: &mut dyn Host,
    args: &[Value],
) -> Result<Value, Thrown> {
    let f = "mb_preferred_mime_name";
    let name = str_arg(host, args, 0, f)?;
    let Some(enc) = Encoding::by_name(&name) else {
        return Err(invalid_encoding(host, f, &name));
    };
    match enc.preferred_mime_name().filter(|n| !n.is_empty()) {
        Some(n) => Ok(Value::str(n)),
        None => {
            let msg = format!(
                "No MIME preferred name corresponding to \"{}\"",
                String::from_utf8_lossy(c_str(&name))
            );
            warn(host, f, &msg)?;
            Ok(Value::Bool(false))
        }
    }
}

/// The current substitute character as mb_get_info and
/// mb_substitute_character give it.
pub(super) fn substitute_value() -> Value {
    let (mode, subst) = illegal_settings();
    match mode {
        illegal_mode::NONE => Value::str("none"),
        illegal_mode::LONG => Value::str("long"),
        illegal_mode::ENTITY => Value::str("entity"),
        _ => Value::Int(subst as i64),
    }
}

/// The settings `mb_get_info("all")` lists, in its order.
const INFO: [&str; 13] = [
    "internal_encoding",
    "http_input",
    "http_output",
    "http_output_conv_mimetypes",
    "mail_charset",
    "mail_header_encoding",
    "mail_body_encoding",
    "illegal_chars",
    "encoding_translation",
    "language",
    "detect_order",
    "substitute_character",
    "strict_detection",
];

/// One setting of mb_get_info (http_input: null when nothing was parsed).
fn info(name: &str) -> Value {
    let on = |b: bool| Value::str(if b { "On" } else { "Off" });
    match name {
        "internal_encoding" => Value::str(internal().name()),
        "http_input" => st(|s| s.http_input_identify).map_or(Value::Null, |e| Value::str(e.name())),
        "http_output" => Value::str(st(|s| s.http_output).name()),
        "http_output_conv_mimetypes" => {
            Value::str(ini(b"mbstring.http_output_conv_mimetypes").unwrap_or_default())
        }
        "mail_charset" => Value::str(language().mail_charset().name()),
        "mail_header_encoding" => Value::str(language().mail_header_encoding().name()),
        "mail_body_encoding" => Value::str(language().mail_body_encoding().name()),
        "illegal_chars" => Value::Int(st(|s| s.illegalchars) as i64),
        "encoding_translation" => on(encoding_translation()),
        "language" => Value::str(language().name()),
        "detect_order" => names(&st(|s| s.detect_order.clone())),
        "substitute_character" => substitute_value(),
        _ => on(strict_detection()),
    }
}

/// `mb_get_info(string $type = "all")`.
pub(super) fn fn_mb_get_info(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_get_info";
    let ty = match args.first() {
        Some(_) => str_arg(host, args, 0, f)?.to_vec(),
        None => b"all".to_vec(),
    };
    if ty.eq_ignore_ascii_case(b"all") {
        let mut a = PhpArray::new();
        for name in INFO {
            match info(name) {
                Value::Null => {}
                v => {
                    a.insert(ArrayKey::from_bytes(name.as_bytes()), v);
                }
            }
        }
        return Ok(Value::Array(a));
    }
    match INFO.iter().find(|n| ty.eq_ignore_ascii_case(n.as_bytes())) {
        Some(name) => Ok(info(name)),
        None => {
            warn(host, f, "argument #1 ($type) must be a valid type")?;
            Ok(Value::Bool(false))
        }
    }
}
