//! php-src's ext/uri (php_uri.c): RFC 3986 URIs and WHATWG URLs.
//!
//! | file | php-src |
//! |---|---|
//! | `mod.rs`, `prelude.php` | php_uri.c and its stub: the classes, the parser registry, the object handlers |
//! | `php_uri_common.rs` | php_uri_common.h, php_uri_common.c: the parser interface |
//! | `uri_parser_rfc3986.rs` | uri_parser_rfc3986.c, over uriparser (rhp-csrc) |
//! | `uri_parser_whatwg.rs` | uri_parser_whatwg.c, over lexbor's url module (rhp-csrc) |
//! | `uri_parser_php_parse_url.rs` | uri_parser_php_parse_url.c |
//!
//! The helpers below that are not named after RFC 3986 or WHATWG serve both
//! classes.
//!
//! The prelude declares the classes; a method's body is one call of a
//! `__uri*` helper with `$this`. An object's URI is its payload: a deep
//! copy per object that nothing changes once it is set, so `with…()`
//! writes to a fresh copy.

use std::rc::Rc;

use rhp_csrc::uriparser::Component;
use rhp_values::ops::deref;
use rhp_values::{mem, ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};

use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers};
use crate::zend::zpp::{self, zval_value_name};
use crate::{Host, Thrown};

pub mod php_uri_common;
mod uri_parser_php_parse_url;
mod uri_parser_rfc3986;
mod uri_parser_whatwg;

pub use php_uri_common::UriParser;
use php_uri_common::{
    set_uri, uri_of, Failure, ParsedUri, Property, ReadMode, RecompositionMode, ERROR,
    EXCEPTION_INVALID_URI,
};
use uri_parser_php_parse_url::PhpParseUrl;
use uri_parser_rfc3986::{Components, Rfc3986, Uris};
use uri_parser_whatwg::WhatWg;

#[cfg(test)]
mod tests;

/// php_uri.stub.php's classes.
pub const PRELUDE_PHP: &str = include_str!("prelude.php");

const COMPARISON_MODE: &str = "Uri\\UriComparisonMode";
const URL_PERCENT_ENCODING_MODE: &str = "Uri\\WhatWg\\UrlPercentEncodingMode";
const URL_VALIDATION_ERROR: &str = "Uri\\WhatWg\\UrlValidationError";

// --- the parsers ----------------------------------------------------------------

/// `uri_parsers`, in MINIT's order.
static PARSERS: &[&dyn UriParser] = &[&Rfc3986, &WhatWg, &PhpParseUrl];

/// `php_uri_get_parser`: the parser a `uri_parser_class` option names, or
/// parse_url()'s without one.
pub fn get_parser(name: Option<&[u8]>) -> Option<&'static dyn UriParser> {
    let name = name.unwrap_or(b"parse_url");
    PARSERS
        .iter()
        .copied()
        .find(|p| p.name().as_bytes() == name)
}

/// `php_uri`: the components as `PHP_URI_COMPONENT_READ_MODE_RAW` reads
/// them, for the engine's own use.
#[derive(Default)]
pub struct PhpUri {
    pub scheme: Option<Vec<u8>>,
    pub user: Option<Vec<u8>>,
    pub password: Option<Vec<u8>>,
    pub host: Option<Vec<u8>>,
    /// 0 when there is none.
    pub port: i64,
    pub path: Option<Vec<u8>>,
    pub query: Option<Vec<u8>>,
    pub fragment: Option<Vec<u8>>,
}

/// `php_uri_parse_to_struct`, silent; `None` when `uri` is not valid.
pub fn parse_to_struct(host: &mut dyn Host, parser: &dyn UriParser, uri: &[u8]) -> Option<PhpUri> {
    let uri = parser.parse(host, uri, None, None, true).ok()?;
    let mut out = PhpUri::default();
    for property in Property::ALL {
        let value = uri.read(property, ReadMode::Raw)?;
        let text = match property {
            Property::Scheme => &mut out.scheme,
            Property::Username => &mut out.user,
            Property::Password => &mut out.password,
            Property::Host => &mut out.host,
            Property::Path => &mut out.path,
            Property::Query => &mut out.query,
            Property::Fragment => &mut out.fragment,
            Property::Port => {
                if let Value::Int(port) = value {
                    out.port = port;
                }
                continue;
            }
        };
        if let Value::Str(s) = value {
            *text = Some(s.as_bytes().to_vec());
        }
    }
    Some(out)
}

/// `php_stream_context_get_uri_parser`: `option` is the wrapper's
/// `uri_parser_class`. The error is for a name that is no parser's.
pub fn stream_context_parser(
    fname: &str,
    option: Option<&Value>,
) -> Result<&'static dyn UriParser, Thrown> {
    let parser = match option.map(deref) {
        None | Some(Value::Null) => get_parser(None),
        Some(Value::Str(name)) => get_parser(Some(name.as_bytes())),
        Some(_) => None,
    };
    parser.ok_or_else(|| {
        Thrown::error(
            "ValueError",
            format!("{fname}(): Provided stream context has invalid value for the \"uri_parser_class\" option"),
        )
    })
}

/// The module's request state.
pub fn reset_state() {
    uri_parser_whatwg::reset_state();
}

/// `object->parser`.
fn parser_of(host: &dyn Host, h: &ObjectHandle) -> Option<&'static dyn UriParser> {
    let class = h.borrow().class;
    get_parser(Some(&host.class_name(class)?))
}

// --- objects --------------------------------------------------------------------

/// `php_uri_object_handler_clone`.
fn object_clone(_: &mut dyn Host, src: &ObjectHandle, dst: &ObjectHandle) -> Result<(), Thrown> {
    if let Some(copy) = uri_of(src).and_then(|uri| uri.clone_uri()) {
        set_uri(dst, copy);
    }
    Ok(())
}

static HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::Custom(object_clone),
    ..ObjectHandlers::STD
};

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "Uri\\Rfc3986\\Uri",
        handlers: &HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "Uri\\WhatWg\\Url",
        handlers: &HANDLERS,
        create_object: true,
    },
];

/// `object_init_ex` of a class with a native state.
fn object_init(host: &mut dyn Host, class: &str) -> Result<ObjectHandle, Thrown> {
    match host.reflect_new_instance(class.as_bytes(), Vec::new(), false)? {
        Value::Object(h) => Ok(h),
        _ => Err(Thrown::error("Error", "Cannot instantiate URI object")),
    }
}

/// Throws while the object being made still has its handle, as php does;
/// without an exception the memory_limit error is pending, and the engine
/// raises that when the builtin returns.
fn fail(host: &mut dyn Host, failure: Failure) -> Result<Value, Thrown> {
    let Some(error) = failure else {
        return Ok(Value::Null);
    };
    host.set_pending_throw(error);
    match host.take_pending_throw() {
        Some(t) => Err(t),
        None => Ok(Value::Null),
    }
}

/// `throw_cannot_recompose_uri_to_string`, and
/// php_uri_property_read_helper's error.
fn read_failure(message: String) -> Result<Value, Thrown> {
    match php_uri_common::failure(ERROR, &message) {
        Some(t) => Err(t),
        None => Ok(Value::Null),
    }
}

fn cannot_recompose(host: &dyn Host, this: &ObjectHandle) -> Result<Value, Thrown> {
    let class = host.class_name(this.borrow().class).unwrap_or_default();
    let class = String::from_utf8_lossy(&class);
    read_failure(format!("Cannot recompose {class} to a string"))
}

/// The object argument `i`.
fn object_arg(args: &[Value], i: usize) -> Option<ObjectHandle> {
    object_handlers::object_of(args.get(i)?)
}

/// The object argument `i` with its URI. php asserts that there is one: no
/// PHP code gets hold of an object before it is constructed or
/// unserialized, unless that failed.
fn uri_arg(args: &[Value], i: usize) -> Result<(ObjectHandle, Rc<dyn ParsedUri>), Thrown> {
    object_arg(args, i)
        .and_then(|h| uri_of(&h).map(|uri| (h, uri)))
        .ok_or_else(|| Thrown::error("Error", "The URI object is not initialized"))
}

/// The string argument `i` (a parameter the prelude declares).
fn str_arg(args: &[Value], i: usize) -> PhpStr {
    match args.get(i).map(deref) {
        Some(Value::Str(s)) => s,
        _ => PhpStr::from_slice(b""),
    }
}

fn property_arg(args: &[Value], i: usize) -> Property {
    Property::by_name(str_arg(args, i).as_bytes()).unwrap_or(Property::Scheme)
}

fn read_mode_arg(args: &[Value], i: usize) -> ReadMode {
    match str_arg(args, i).as_bytes() {
        b"raw" => ReadMode::Raw,
        b"unicode" => ReadMode::NormalizedUnicode,
        _ => ReadMode::NormalizedAscii,
    }
}

// --- methods --------------------------------------------------------------------

fn readonly_object(host: &dyn Host, h: &ObjectHandle) -> Thrown {
    let class = host.class_name(h.borrow().class).unwrap_or_default();
    let class = String::from_utf8_lossy(&class);
    Thrown::error(
        "Error",
        format!("Cannot modify readonly object of class {class}"),
    )
}

/// `pass_errors_by_ref_and_free`: `args[i]` is `[&$errors]`, or null when the
/// caller did not pass the parameter.
fn pass_errors(host: &mut dyn Host, args: &[Value], i: usize, errors: Value) -> Result<(), Thrown> {
    let Some(Value::Array(a)) = args.get(i) else {
        return Ok(());
    };
    let Some(r) = a.get(&ArrayKey::Int(0)) else {
        return Ok(());
    };
    // A refused assignment makes its exception while the errors live.
    let assigned = zpp::try_assign_ref(host, std::slice::from_ref(r), 0, errors.clone());
    assigned.map_err(|t| {
        let before = host.take_pending_throw();
        host.set_pending_throw(t.clone());
        let thrown = host.take_pending_throw();
        if let Some(before) = before {
            host.set_pending_throw(before);
        }
        thrown.unwrap_or(t)
    })
}

/// [`fail`], with the errors parameter `args[i]` set to an empty array.
fn fail_without_errors(
    host: &mut dyn Host,
    failure: Failure,
    args: &[Value],
    i: usize,
) -> Result<Value, Thrown> {
    let failed = fail(host, failure);
    match (
        pass_errors(host, args, i, Value::Array(PhpArray::new())),
        failed,
    ) {
        (Ok(()), failed) => failed,
        (Err(t), Err(previous)) => Err(host.chain_thrown(t, previous)),
        (Err(t), Ok(_)) => Err(t),
    }
}

/// php_uri_instantiate_uri from the parser on: `args[errors_at]` is the
/// errors parameter; with `silent` a failure is `None`.
fn instantiate(
    host: &mut dyn Host,
    parser: &dyn UriParser,
    object: &ObjectHandle,
    args: &[Value],
    errors_at: usize,
    silent: bool,
) -> Result<Option<()>, Thrown> {
    let uri = str_arg(args, 1);
    let base = object_arg(args, 2).and_then(|h| uri_of(&h));
    let mut errors = None;
    let wanted = matches!(args.get(errors_at), Some(Value::Array(_)));
    let parsed = parser.parse(
        host,
        uri.as_bytes(),
        base.as_deref(),
        wanted.then_some(&mut errors),
        silent,
    );
    match parsed {
        Err(e) if !silent => {
            return fail_without_errors(host, e, args, errors_at).map(|_| None);
        }
        parsed => {
            if let Some(errors) = errors {
                pass_errors(host, args, errors_at, errors)?;
            }
            match parsed {
                Ok(uri) => set_uri(object, uri),
                Err(e) => return fail(host, e).map(|_| None),
            }
        }
    }
    Ok(Some(()))
}

/// `__uri_construct($this, $uri, $base, $errors)`: php_uri_instantiate_uri
/// for a constructor.
fn fn_construct(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(this) = object_arg(args, 0) else {
        return Ok(Value::Null);
    };
    if uri_of(&this).is_some() {
        return Err(readonly_object(host, &this));
    }
    let Some(parser) = parser_of(host, &this) else {
        return Ok(Value::Null);
    };
    instantiate(host, parser, &this, args, 3, false)?;
    Ok(Value::Null)
}

/// `__uri_parse($class, $uri, $base, $throw, $errors)`:
/// php_uri_instantiate_uri for `parse()` (null when it fails) and
/// `resolve()`.
fn fn_parse(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(parser) = get_parser(Some(str_arg(args, 0).as_bytes())) else {
        return Ok(Value::Null);
    };
    let silent = !matches!(args.get(3), Some(Value::Bool(true)));
    let new = object_init(host, parser.name())?;
    let done = instantiate(host, parser, &new, args, 4, silent)?;
    Ok(done.map_or(Value::Null, |()| Value::Object(new)))
}

/// `__uri_read($this, $property, $mode)`: php_uri_property_read_helper.
fn fn_read(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, uri) = uri_arg(args, 0)?;
    let property = property_arg(args, 1);
    match uri.read(property, read_mode_arg(args, 2)) {
        Some(v) => Ok(v),
        None => {
            let name = property.name();
            read_failure(format!("The {name} component cannot be retrieved"))
        }
    }
}

/// A copy of the object `args[0]` whose URI `write` changed:
/// php_uri_property_write_helper.
fn with(
    host: &mut dyn Host,
    args: &[Value],
    write: impl FnOnce(&mut dyn Host, &mut dyn ParsedUri) -> Result<(), Failure>,
) -> Result<Value, Thrown> {
    let (this, uri) = uri_arg(args, 0)?;
    let Some(parser) = parser_of(host, &this) else {
        return Ok(Value::Null);
    };
    let new = object_init(host, parser.name())?;
    let Some(mut copy) = uri.clone_uri() else {
        return Ok(Value::Null);
    };
    match write(host, copy.as_mut()) {
        Ok(()) => {
            set_uri(&new, copy);
            Ok(Value::Object(new))
        }
        Err(e) => fail(host, e),
    }
}

/// `__uri_with($this, $property, $value)`.
fn fn_with(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let property = property_arg(args, 1);
    let value = args.get(2).map(deref).unwrap_or(Value::Null);
    with(host, args, |host, uri| uri.write(host, property, &value))
}

/// `__uri_equals($this, $that, $comparisonMode, $argc)`: uri_equals. The
/// classes are final, so both are of the same one. With one argument the
/// fragments don't count; a second must be a mode.
fn fn_equals(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let mut exclude_fragment = true;
    if matches!(args.get(3), Some(Value::Int(argc)) if *argc > 1) {
        let mode = args.get(2).map(deref).unwrap_or(Value::Null);
        if host.object_class_name(&mode).as_deref() != Some(COMPARISON_MODE.as_bytes()) {
            let class = object_arg(args, 0)
                .and_then(|this| host.class_name(this.borrow().class))
                .unwrap_or_default();
            return Err(Thrown::type_error(format!(
                "{}::equals(): Argument #2 ($comparisonMode) must be of type {COMPARISON_MODE}, {} given",
                String::from_utf8_lossy(&class),
                zval_value_name(host, &mode)
            )));
        }
        exclude_fragment = !matches!(
            host.object_prop(&mode, b"name"),
            Some(Value::Str(s)) if s.as_bytes() == b"IncludeFragment"
        );
    }
    let mut texts = [Vec::new(), Vec::new()];
    for (i, text) in texts.iter_mut().enumerate() {
        let (object, uri) = uri_arg(args, i)?;
        match uri.recompose(RecompositionMode::NormalizedAscii, exclude_fragment) {
            Some(s) => *text = s,
            None => return cannot_recompose(host, &object),
        }
    }
    Ok(Value::Bool(texts[0] == texts[1]))
}

/// `__uri_to_string($this, $mode)`.
fn fn_to_string(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (this, uri) = uri_arg(args, 0)?;
    let mode = match str_arg(args, 1).as_bytes() {
        b"raw" => RecompositionMode::RawAscii,
        b"unicode" => RecompositionMode::RawUnicode,
        _ => RecompositionMode::NormalizedAscii,
    };
    match uri.recompose(mode, false) {
        Some(s) => Ok(Value::str(s)),
        None => cannot_recompose(host, &this),
    }
}

/// `__uri_unserialize($this, $data)`: uri_unserialize.
fn fn_unserialize(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(this) = object_arg(args, 0) else {
        return Ok(Value::Null);
    };
    let Some(parser) = parser_of(host, &this) else {
        return Ok(Value::Null);
    };
    let invalid = Thrown::error(
        "Exception",
        format!("Invalid serialization data for {} object", parser.name()),
    );
    if uri_of(&this).is_some() {
        let readonly = readonly_object(host, &this);
        return Err(host.chain_thrown(invalid, readonly));
    }
    let Some(Value::Array(data)) = args.get(1).map(deref) else {
        return Err(invalid);
    };
    // The state, [["uri" => …], []]: a reference is no array or string.
    let text = match data.get(&ArrayKey::Int(0)) {
        Some(Value::Array(state)) if data.len() == 2 && state.len() == 1 => {
            match state.get(&ArrayKey::from_bytes(b"uri")) {
                Some(Value::Str(s)) => s.clone(),
                _ => return Err(invalid),
            }
        }
        _ => return Err(invalid),
    };
    match parser.parse(host, text.as_bytes(), None, None, true) {
        Ok(uri) => set_uri(&this, uri),
        Err(_) if mem::has_oom() => return Ok(Value::Null),
        Err(_) => return Err(invalid),
    }
    match data.get(&ArrayKey::Int(1)) {
        Some(Value::Array(properties)) if properties.is_empty() => Ok(Value::Null),
        _ => Err(invalid),
    }
}

/// `__uri_debug_info($this)`: uri_get_debug_properties.
fn fn_debug_info(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let mut out = PhpArray::new();
    if let Some(uri) = object_arg(args, 0).and_then(|h| uri_of(&h)) {
        for property in Property::ALL {
            if let Some(v) = uri.read(property, ReadMode::Raw) {
                out.insert(ArrayKey::from_bytes(property.name().as_bytes()), v);
            }
        }
    }
    Ok(Value::Array(out))
}

// --- Uri\Rfc3986 ----------------------------------------------------------------

fn enum_case(host: &mut dyn Host, class: &str, name: &str) -> Result<Value, Thrown> {
    let case = host.class_constant_eval(class.as_bytes(), name.as_bytes(), true)?;
    Ok(case.unwrap_or(Value::Null))
}

/// `__uri_rfc3986($method, $this, …)`: what only `Uri\Rfc3986\Uri` has.
fn fn_rfc3986(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = str_arg(args, 0);
    let args = args.get(1..).unwrap_or_default();
    if method.as_bytes() == b"withUserInfo" {
        let value = args.get(1).map(deref).unwrap_or(Value::Null);
        return with(host, args, |_, uri| {
            match (uri as &mut dyn std::any::Any).downcast_mut() {
                Some(uris) => uri_parser_rfc3986::write_value(uris, Component::UserInfo, &value),
                None => Err(None),
            }
        });
    }
    let (_, uri) = uri_arg(args, 0)?;
    let Some(uris) = uri_parser_rfc3986::uris(&*uri) else {
        return Ok(Value::Null);
    };
    match method.as_bytes() {
        b"getUriType" => enum_case(host, "Uri\\Rfc3986\\UriType", uris.uri_type()),
        b"getHostType" => match uris.host_type() {
            Some(case) => enum_case(host, "Uri\\Rfc3986\\UriHostType", case),
            None => Ok(Value::Null),
        },
        // getUserInfo, getRawUserInfo
        _ => match uris.userinfo(read_mode_arg(args, 1)) {
            Some(v) => Ok(v),
            None => read_failure("The userinfo component cannot be retrieved".into()),
        },
    }
}

/// `__uri_rfc3986_validate($component, $value)`: the check of a
/// `UriBuilder` setter. Null needs none.
fn fn_rfc3986_validate(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = str_arg(args, 0);
    let component = match name.as_bytes() {
        b"scheme" => Component::Scheme,
        b"userinfo" => Component::UserInfo,
        b"host" => Component::Host,
        b"port" => Component::Port,
        b"path" => Component::Path,
        b"query" => Component::Query,
        _ => Component::Fragment,
    };
    let well_formed = match args.get(1).map(deref) {
        Some(Value::Str(s)) => uri_parser_rfc3986::validate(component, s.as_bytes()),
        Some(Value::Int(n)) => uri_parser_rfc3986::validate(component, n.to_string().as_bytes()),
        _ => true,
    };
    if well_formed {
        return Ok(Value::Null);
    }
    let name = String::from_utf8_lossy(name.as_bytes());
    Err(Thrown::error(
        EXCEPTION_INVALID_URI,
        format!("The specified {name} is malformed"),
    ))
}

/// `__uri_rfc3986_build($base, $scheme, $userinfo, $host, $port, $path,
/// $query, $fragment)`: `UriBuilder::build()` with the builder's
/// properties.
fn fn_rfc3986_build(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let base = object_arg(args, 0).and_then(|h| uri_of(&h));
    let base: Option<&Uris> = base.as_deref().and_then(uri_parser_rfc3986::uris);
    let c: Vec<Value> = args.iter().skip(1).map(deref).collect();
    let [scheme, userinfo, host_text, port, path, query, fragment] = c.as_slice() else {
        return Ok(Value::Null);
    };
    let components = Components {
        scheme,
        userinfo,
        host: host_text,
        port,
        path,
        query,
        fragment,
    };
    match uri_parser_rfc3986::build(base, &components) {
        Ok(uris) => {
            let new = object_init(host, Rfc3986.name())?;
            set_uri(&new, Box::new(uris));
            Ok(Value::Object(new))
        }
        Err(e) => fail(host, e),
    }
}

// --- Uri\WhatWg -----------------------------------------------------------------

/// `__uri_whatwg($method, $this)`: what only `Uri\WhatWg\Url` has.
fn fn_whatwg(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, uri) = uri_arg(args, 1)?;
    let Some(url) = uri_parser_whatwg::url(&*uri) else {
        return Ok(Value::Null);
    };
    match str_arg(args, 0).as_bytes() {
        b"isSpecialScheme" => Ok(Value::Bool(url.is_special())),
        // getHostType
        _ => match uri_parser_whatwg::host_type(url) {
            Some(case) => enum_case(host, "Uri\\WhatWg\\UrlHostType", case),
            None => Ok(Value::Null),
        },
    }
}

/// `__uri_whatwg_validate($component, $value)`: the check of a `UrlBuilder`
/// setter. Null needs none.
fn fn_whatwg_validate(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let valid = match (str_arg(args, 0).as_bytes(), args.get(1).map(deref)) {
        (b"scheme", Some(Value::Str(s))) => uri_parser_whatwg::check_scheme(host, s.as_bytes()),
        (b"host", Some(Value::Str(s))) => uri_parser_whatwg::check_host(host, s.as_bytes()),
        (_, Some(Value::Int(port))) => uri_parser_whatwg::check_port(host, port),
        _ => Ok(()),
    };
    match valid {
        Ok(()) => Ok(Value::Null),
        Err(e) => fail(host, e),
    }
}

/// `__uri_whatwg_build($base, $errors, $scheme, $username, $password, $host,
/// $port, $path, $query, $fragment)`: `UrlBuilder::build()` with the
/// builder's properties.
fn fn_whatwg_build(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let base = object_arg(args, 0).and_then(|h| uri_of(&h));
    let base = base.as_deref().and_then(uri_parser_whatwg::url);
    let c: Vec<Value> = args.iter().skip(2).map(deref).collect();
    let [scheme, username, password, host_text, port, path, query, fragment] = c.as_slice() else {
        return Ok(Value::Null);
    };
    let components = uri_parser_whatwg::Components {
        scheme,
        username,
        password,
        host: host_text,
        port,
        path,
        query,
        fragment,
    };
    let built = match uri_parser_whatwg::build(host, base, &components) {
        // (a failed assignment is reported again by the one that follows
        // every failure)
        Ok((url, errors)) => match pass_errors(host, args, 1, errors) {
            Ok(()) => Ok(url),
            Err(t) => Err(Some(t)),
        },
        Err(e) => Err(e),
    };
    match built {
        Ok(url) => {
            let new = object_init(host, WhatWg.name())?;
            set_uri(&new, Box::new(url));
            Ok(Value::Object(new))
        }
        Err(e) => fail_without_errors(host, e, args, 1),
    }
}

/// `Uri\WhatWg\url_percent_encode()`.
fn fn_url_percent_encode(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    // Z_PARAM_ENUM
    let mode = args.get(1).map(deref).unwrap_or(Value::Null);
    let is_mode = host
        .object_class_name(&mode)
        .is_some_and(|class| class.eq_ignore_ascii_case(URL_PERCENT_ENCODING_MODE.as_bytes()));
    if !is_mode {
        let given = zval_value_name(host, &mode);
        return Err(Thrown::type_error(format!(
            "Uri\\WhatWg\\url_percent_encode(): Argument #2 ($mode) must be of type \
             {URL_PERCENT_ENCODING_MODE}, {given} given"
        )));
    }
    let mode = match host.object_prop(&mode, b"name") {
        Some(Value::Str(s)) => s,
        _ => PhpStr::from_slice(b""),
    };
    match uri_parser_whatwg::percent_encode(str_arg(args, 0).as_bytes(), mode.as_bytes()) {
        Some(s) => Ok(Value::str(s)),
        None => fail(
            host,
            php_uri_common::failure(ERROR, "Cannot percent-encode input"),
        ),
    }
}

/// `__uri_check_validation_errors($errors)`: InvalidUrlException's check of
/// its second argument (is_list_of_whatwg_validation_errors).
fn fn_check_validation_errors(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(Value::Array(errors)) = args.first().map(deref) else {
        return Ok(Value::Null);
    };
    // A reference may change its type later, so it is none. (The class is
    // final.)
    let is_error = |v: &Value| {
        matches!(v, Value::Object(_))
            && host.object_class_name(v).as_deref() == Some(URL_VALIDATION_ERROR.as_bytes())
    };
    let is_list = errors
        .keys()
        .enumerate()
        .all(|(i, k)| matches!(k, ArrayKey::Int(n) if usize::try_from(n) == Ok(i)));
    if is_list && errors.values().all(is_error) {
        return Ok(Value::Null);
    }
    Err(zpp::value_error(
        "Uri\\WhatWg\\InvalidUrlException::__construct",
        2,
        "errors",
        &format!("must be a list of {URL_VALIDATION_ERROR}"),
    ))
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[("Uri\\WhatWg\\url_percent_encode", fn_url_percent_encode)],
    );
    // The registry is keyed by lowercase name.
    if let Some(b) = m.remove("Uri\\WhatWg\\url_percent_encode") {
        m.insert("uri\\whatwg\\url_percent_encode", b);
    }
    crate::register_helpers(
        m,
        &[
            ("__uri_construct", fn_construct, 4, Some(4)),
            ("__uri_parse", fn_parse, 5, Some(5)),
            ("__uri_read", fn_read, 3, Some(3)),
            ("__uri_with", fn_with, 3, Some(3)),
            ("__uri_equals", fn_equals, 4, Some(4)),
            ("__uri_to_string", fn_to_string, 2, Some(2)),
            ("__uri_unserialize", fn_unserialize, 2, Some(2)),
            ("__uri_debug_info", fn_debug_info, 1, Some(1)),
            ("__uri_rfc3986", fn_rfc3986, 2, Some(3)),
            ("__uri_rfc3986_validate", fn_rfc3986_validate, 2, Some(2)),
            ("__uri_rfc3986_build", fn_rfc3986_build, 8, Some(8)),
            ("__uri_whatwg", fn_whatwg, 2, Some(2)),
            ("__uri_whatwg_validate", fn_whatwg_validate, 2, Some(2)),
            ("__uri_whatwg_build", fn_whatwg_build, 10, Some(10)),
            (
                "__uri_check_validation_errors",
                fn_check_validation_errors,
                1,
                Some(1),
            ),
        ],
    );
}
