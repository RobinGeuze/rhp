//! php-src's ext/uri (php_uri.c): RFC 3986 URIs and WHATWG URLs.
//!
//! | file | php-src |
//! |---|---|
//! | `mod.rs`, `prelude.php` | php_uri.c and its stub: the classes, the parser registry, the object handlers |
//! | `php_uri_common.rs` | php_uri_common.h, php_uri_common.c: the parser interface |
//! | `uri_parser_rfc3986.rs` | uri_parser_rfc3986.c, over uriparser (rhp-csrc) |
//! | `uri_parser_php_parse_url.rs` | uri_parser_php_parse_url.c |
//!
//! `Uri\WhatWg\Url`, `UrlBuilder` and `url_percent_encode()` are not here
//! yet: uri_parser_whatwg.c, over lexbor's url module (rhp-csrc compiles
//! it), becomes a third [`UriParser`] in [`PARSERS`]. The helpers below
//! that are not named after RFC 3986 serve both classes.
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
use crate::zend::zpp::zval_value_name;
use crate::{Host, Thrown};

pub mod php_uri_common;
mod uri_parser_php_parse_url;
mod uri_parser_rfc3986;

use php_uri_common::{
    set_uri, uri_of, Failure, ParsedUri, Property, ReadMode, RecompositionMode, UriParser, ERROR,
    EXCEPTION_INVALID_URI,
};
use uri_parser_php_parse_url::PhpParseUrl;
use uri_parser_rfc3986::{Components, Rfc3986, Uris};

#[cfg(test)]
mod tests;

/// php_uri.stub.php's classes.
pub const PRELUDE_PHP: &str = include_str!("prelude.php");

const COMPARISON_MODE: &str = "Uri\\UriComparisonMode";
const URL_VALIDATION_ERROR: &str = "Uri\\WhatWg\\UrlValidationError";

// --- the parsers ----------------------------------------------------------------

/// `uri_parsers`, in MINIT's order.
static PARSERS: &[&dyn UriParser] = &[&Rfc3986, &PhpParseUrl];

/// `php_uri_get_parser`: the parser a `uri_parser_class` option names, or
/// parse_url()'s without one.
pub fn get_parser(name: Option<&[u8]>) -> Option<&'static dyn UriParser> {
    let name = name.unwrap_or(b"parse_url");
    PARSERS
        .iter()
        .copied()
        .find(|p| p.name().as_bytes() == name)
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

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "Uri\\Rfc3986\\Uri",
    handlers: &ObjectHandlers {
        clone_obj: CloneObj::Custom(object_clone),
        ..ObjectHandlers::STD
    },
    create_object: true,
}];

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

/// `__uri_construct($this, $uri, $base)`: php_uri_instantiate_uri for a
/// constructor.
fn fn_construct(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(this) = object_arg(args, 0) else {
        return Ok(Value::Null);
    };
    if uri_of(&this).is_some() {
        return Err(readonly_object(host, &this));
    }
    let base = object_arg(args, 2).and_then(|h| uri_of(&h));
    let Some(parser) = parser_of(host, &this) else {
        return Ok(Value::Null);
    };
    match parser.parse(
        host,
        str_arg(args, 1).as_bytes(),
        base.as_deref(),
        None,
        false,
    ) {
        Ok(uri) => {
            set_uri(&this, uri);
            Ok(Value::Null)
        }
        Err(e) => fail(host, e),
    }
}

/// `__uri_parse($class, $uri, $base, $throw)`: php_uri_instantiate_uri for
/// `parse()` (null when it fails) and `resolve()`.
fn fn_parse(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(parser) = get_parser(Some(str_arg(args, 0).as_bytes())) else {
        return Ok(Value::Null);
    };
    let base = object_arg(args, 2).and_then(|h| uri_of(&h));
    let silent = !matches!(args.get(3), Some(Value::Bool(true)));
    let new = object_init(host, parser.name())?;
    match parser.parse(
        host,
        str_arg(args, 1).as_bytes(),
        base.as_deref(),
        None,
        silent,
    ) {
        Ok(uri) => {
            set_uri(&new, uri);
            Ok(Value::Object(new))
        }
        Err(e) => fail(host, e),
    }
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
    Err(crate::zend::zpp::value_error(
        "Uri\\WhatWg\\InvalidUrlException::__construct",
        2,
        "errors",
        &format!("must be a list of {URL_VALIDATION_ERROR}"),
    ))
}

pub fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__uri_construct", fn_construct, 3, Some(3)),
            ("__uri_parse", fn_parse, 4, Some(4)),
            ("__uri_read", fn_read, 3, Some(3)),
            ("__uri_with", fn_with, 3, Some(3)),
            ("__uri_equals", fn_equals, 4, Some(4)),
            ("__uri_to_string", fn_to_string, 2, Some(2)),
            ("__uri_unserialize", fn_unserialize, 2, Some(2)),
            ("__uri_debug_info", fn_debug_info, 1, Some(1)),
            ("__uri_rfc3986", fn_rfc3986, 2, Some(3)),
            ("__uri_rfc3986_validate", fn_rfc3986_validate, 2, Some(2)),
            ("__uri_rfc3986_build", fn_rfc3986_build, 8, Some(8)),
            (
                "__uri_check_validation_errors",
                fn_check_validation_errors,
                1,
                Some(1),
            ),
        ],
    );
}
