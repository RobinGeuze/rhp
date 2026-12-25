//! php-src's ext/uri/uri_parser_whatwg.c: `Uri\WhatWg\Url`'s parser, over
//! lexbor's url module (rhp-csrc).

use std::any::Any;
use std::cell::RefCell;

use rhp_csrc::lexbor::url::{Arena, Component, EncodeSet, HostType, Input, State, Url};
use rhp_values::{mem, Value};

use super::php_uri_common::{
    failure, Failure, ParsedUri, Property, ReadMode, RecompositionMode, UriParser, ERROR,
};
use super::{enum_case, URL_VALIDATION_ERROR};
use crate::{Host, Thrown};

const INVALID_URL_EXCEPTION: &str = "Uri\\WhatWg\\InvalidUrlException";
const ERROR_TYPE: &str = "Uri\\WhatWg\\UrlValidationErrorType";

thread_local! {
    /// `lexbor_parser` and what goes with it. Made on first use; URLs that
    /// outlive the request's reset keep it alive.
    static ARENA: RefCell<Option<Arena>> = const { RefCell::new(None) };
}

pub fn reset_state() {
    ARENA.with(|a| a.take());
}

/// `None` past memory_limit.
fn arena() -> Option<Arena> {
    ARENA.with(|a| {
        let mut a = a.borrow_mut();
        if a.is_none() {
            *a = Arena::new();
        }
        a.clone()
    })
}

// --- errors ---------------------------------------------------------------------

/// `get_reason_from_error_type`, by lexbor's `lxb_url_error_type_t`: the
/// case of `Uri\WhatWg\UrlValidationErrorType`, and whether it is a failure.
const ERROR_TYPES: [(&str, bool); 29] = [
    ("DomainToAscii", true),
    ("DomainToUnicode", false),
    ("DomainInvalidCodePoint", true),
    ("HostInvalidCodePoint", true),
    ("Ipv4EmptyPart", false),
    ("Ipv4TooManyParts", true),
    ("Ipv4NonNumericPart", true),
    ("Ipv4NonDecimalPart", false),
    ("Ipv4OutOfRangePart", true),
    ("Ipv6Unclosed", true),
    ("Ipv6InvalidCompression", true),
    ("Ipv6TooManyPieces", true),
    ("Ipv6MultipleCompression", true),
    ("Ipv6InvalidCodePoint", true),
    ("Ipv6TooFewPieces", true),
    ("Ipv4InIpv6TooManyPieces", true),
    ("Ipv4InIpv6InvalidCodePoint", true),
    ("Ipv4InIpv6OutOfRangePart", true),
    ("Ipv4InIpv6TooFewParts", true),
    ("InvalidUrlUnit", false),
    ("SpecialSchemeMissingFollowingSolidus", false),
    ("MissingSchemeNonRelativeUrl", true),
    ("InvalidReverseSoldius", false),
    ("InvalidCredentials", false),
    ("HostMissing", true),
    ("PortOutOfRange", true),
    ("PortInvalid", true),
    ("FileInvalidWindowsDriveLetter", false),
    ("FileInvalidWindowsDriveLetterHost", false),
];

// Those that uri_parser_whatwg.c itself reports.
const HOST_INVALID_CODE_POINT: usize = 3;
const INVALID_URL_UNIT: usize = 19;
const MISSING_SCHEME_NON_RELATIVE_URL: usize = 21;
const PORT_OUT_OF_RANGE: usize = 25;
const PORT_INVALID: usize = 26;

/// `append_validation_error`: the reason when it is a failure.
fn append_validation_error(
    host: &mut dyn Host,
    errors: &mut Vec<Value>,
    kind: usize,
    context: &[u8],
) -> Result<Option<&'static str>, Thrown> {
    let Some(&(reason, is_failure)) = ERROR_TYPES.get(kind) else {
        return Ok(None);
    };
    let class = URL_VALIDATION_ERROR.as_bytes();
    let error = host.reflect_new_instance(class, Vec::new(), false)?;
    host.reflect_set_prop(&error, class, b"context", Value::str(context))?;
    let case = enum_case(host, ERROR_TYPE, reason)?;
    host.reflect_set_prop(&error, class, b"type", case)?;
    host.reflect_set_prop(&error, class, b"failure", Value::Bool(is_failure))?;
    errors.push(error);
    Ok(is_failure.then_some(reason))
}

/// `fill_errors_inner`: takes the errors out of the log; the reason of the
/// first failure. `input` is what the parser read.
fn fill_errors(
    host: &mut dyn Host,
    arena: &Arena,
    input: &Input,
    errors: &mut Vec<Value>,
) -> Result<Option<&'static str>, Thrown> {
    let mut reason = None;
    for e in arena.errors(input) {
        let failure = append_validation_error(host, errors, e.kind, &e.context)?;
        reason = reason.or(failure);
        if mem::has_oom() {
            break;
        }
    }
    Ok(reason)
}

fn list(errors: Vec<Value>) -> Value {
    crate::host::list_value(errors)
}

/// An `InvalidUrlException` with its errors (no constructor runs).
fn exception(host: &mut dyn Host, message: &str, errors: Vec<Value>) -> Failure {
    if mem::has_oom() {
        return None;
    }
    let class = INVALID_URL_EXCEPTION.as_bytes();
    let made = host
        .reflect_new_instance(class, Vec::new(), false)
        .and_then(|e| {
            host.reflect_set_prop(&e, b"Exception", b"message", Value::str(message))?;
            host.reflect_set_prop(&e, class, b"errors", list(errors))?;
            Ok(e)
        });
    Some(match made {
        Ok(Value::Object(h)) => Thrown::Object(h),
        Ok(_) => Thrown::error(INVALID_URL_EXCEPTION, message),
        Err(t) => t,
    })
}

/// "The specified … is malformed (…)".
fn malformed(host: &mut dyn Host, what: &str, reason: Option<&str>, errors: Vec<Value>) -> Failure {
    let reason = reason.map(|r| format!(" ({r})")).unwrap_or_default();
    exception(
        host,
        &format!("The specified {what} is malformed{reason}"),
        errors,
    )
}

/// `throw_invalid_url_exception_during_write`. `earlier`: the errors of the
/// components a builder has written before
/// (`php_uri_parser_whatwg_build_errors_into_exception`).
fn write_failure(
    host: &mut dyn Host,
    arena: &Arena,
    input: &Input,
    what: &str,
    earlier: &[Value],
) -> Failure {
    let mut errors = earlier.to_vec();
    match fill_errors(host, arena, input, &mut errors) {
        Ok(reason) => malformed(host, what, reason, errors),
        Err(t) => Some(t),
    }
}

/// `php_uri_parser_whatwg_component_error`; without a kind there is no
/// reason.
fn component_error(
    host: &mut dyn Host,
    what: &str,
    kind: Option<usize>,
    earlier: &[Value],
) -> Failure {
    let mut errors = earlier.to_vec();
    let Some(kind) = kind else {
        return malformed(host, what, None, errors);
    };
    match append_validation_error(host, &mut errors, kind, b"") {
        // (every kind that gets here is a failure)
        Ok(reason) => malformed(host, what, reason, errors),
        Err(t) => Some(t),
    }
}

fn out_of_memory() -> Failure {
    failure(ERROR, "Memory allocation error")
}

// --- components -----------------------------------------------------------------

/// `php_uri_parser_whatwg_host_type_read`: the case of
/// `Uri\WhatWg\UrlHostType`.
pub fn host_type(url: &Url) -> Option<&'static str> {
    url.host_type().map(|t| match t {
        HostType::Ipv4 => "IpV4",
        HostType::Ipv6 => "IpV6",
        HostType::Domain => "Domain",
        HostType::Empty => "Empty",
        HostType::Opaque => "Opaque",
    })
}

/// `php_uri_parser_whatwg_*_write` of a string, an int (the port) or null;
/// returns the text that the log's errors are in.
fn write(
    host: &mut dyn Host,
    url: &mut Url,
    property: Property,
    value: &Value,
    earlier: &[Value],
) -> Result<Input, Failure> {
    let input = Input::new(match value {
        Value::Str(s) => s.as_bytes(),
        _ => b"",
    });
    let (component, what) = match property {
        Property::Scheme => (Component::Scheme, "scheme"),
        Property::Username => (Component::Username, "username"),
        Property::Password => (Component::Password, "password"),
        Property::Host => (Component::Host, "host"),
        Property::Path => (Component::Path, "path"),
        Property::Query => (Component::Query, "query string"),
        Property::Fragment => (Component::Fragment, "fragment"),
        Property::Port => {
            let port = match value {
                Value::Int(n) => Some(*n),
                _ => None,
            };
            return if url.set_port(port) {
                Ok(input)
            } else {
                Err(write_failure(host, url.arena(), &input, "port", earlier))
            };
        }
    };
    if url.set(component, &input) {
        Ok(input)
    } else {
        Err(write_failure(host, url.arena(), &input, what, earlier))
    }
}

impl ParsedUri for Url {
    fn clone_uri(&self) -> Option<Box<dyn ParsedUri>> {
        Some(Box::new(self.try_clone()?))
    }

    fn recompose(&self, mode: RecompositionMode, exclude_fragment: bool) -> Option<Vec<u8>> {
        let unicode = mode == RecompositionMode::RawUnicode;
        let out = self.serialize(unicode, exclude_fragment);
        (!mem::has_oom()).then_some(out)
    }

    fn read(&self, property: Property, mode: ReadMode) -> Option<Value> {
        let text = |c| Some(self.text(c).map_or(Value::Null, Value::str));
        // A URL includes credentials if its username or password is not
        // the empty string.
        let credential = |c| {
            let [username, password] = [Component::Username, Component::Password]
                .map(|c| self.text(c).unwrap_or_default());
            Some(if username.is_empty() && password.is_empty() {
                Value::Null
            } else {
                Value::str(if c == Component::Username {
                    username
                } else {
                    password
                })
            })
        };
        match property {
            Property::Scheme => text(Component::Scheme),
            Property::Username => credential(Component::Username),
            Property::Password => credential(Component::Password),
            Property::Host if self.host_type().is_none() => Some(Value::Null),
            Property::Host => {
                let host = self.host(mode == ReadMode::NormalizedUnicode);
                (!mem::has_oom()).then(|| Value::str(host))
            }
            Property::Port => Some(self.port().map_or(Value::Null, |p| Value::Int(p.into()))),
            Property::Path => Some(Value::str(self.text(Component::Path).unwrap_or_default())),
            Property::Query => text(Component::Query),
            Property::Fragment => text(Component::Fragment),
        }
    }

    fn write(
        &mut self,
        host: &mut dyn Host,
        property: Property,
        value: &Value,
    ) -> Result<(), Failure> {
        write(host, self, property, value, &[]).map(|_| ())
    }
}

/// A URL of this parser.
pub fn url(uri: &dyn ParsedUri) -> Option<&Url> {
    (uri as &dyn Any).downcast_ref()
}

/// `php_uri_parser_whatwg`.
pub struct WhatWg;

impl UriParser for WhatWg {
    fn name(&self) -> &'static str {
        "Uri\\WhatWg\\Url"
    }

    /// `php_uri_parser_whatwg_parse_ex`. `errors`, when wanted, is always
    /// an array.
    fn parse(
        &self,
        host: &mut dyn Host,
        uri: &[u8],
        base: Option<&dyn ParsedUri>,
        errors: Option<&mut Option<Value>>,
        silent: bool,
    ) -> Result<Box<dyn ParsedUri>, Failure> {
        let arena = arena().ok_or(None::<Thrown>)?;
        let input = Input::new(uri);
        let parsed = arena.parse(&input, base.and_then(url));
        if mem::has_oom() {
            return Err(None);
        }
        let throws = parsed.is_none() && !silent;
        let mut failure = None;
        if throws || errors.is_some() {
            let mut list = Vec::new();
            let reason = fill_errors(host, &arena, &input, &mut list).map_err(Some)?;
            if mem::has_oom() {
                return Err(None);
            }
            if throws {
                failure = malformed(host, "URI", reason, list.clone());
            }
            if let Some(errors) = errors {
                *errors = Some(self::list(list));
            }
        }
        match parsed {
            Some(url) => Ok(Box::new(url)),
            None => Err(failure),
        }
    }
}

// --- percent encoding -----------------------------------------------------------

/// `url_percent_encode()` with the case of `UrlPercentEncodingMode`; `None`
/// past memory_limit.
pub fn percent_encode(text: &[u8], mode: &[u8]) -> Option<Vec<u8>> {
    let set = match mode {
        b"Username" | b"Password" => EncodeSet::Userinfo,
        b"OpaqueHost" | b"OpaquePath" => EncodeSet::C0,
        b"Path" => EncodeSet::Path,
        b"PathSegment" => EncodeSet::PathSegment,
        b"Query" => EncodeSet::Query,
        b"SpecialQuery" => EncodeSet::SpecialQuery,
        b"FormQuery" => EncodeSet::Form,
        _ => EncodeSet::Fragment,
    };
    arena()?.percent_encode(text, set)
}

// --- UrlBuilder's setters -------------------------------------------------------

fn is_tab_or_newline(c: u8) -> bool {
    matches!(c, b'\t' | b'\n' | b'\r')
}

fn without_tabs_and_newlines(text: &[u8]) -> impl Iterator<Item = u8> + '_ {
    text.iter().copied().filter(|&c| !is_tab_or_newline(c))
}

/// `php_uri_parser_whatwg_scheme_validate`.
pub fn check_scheme(host: &mut dyn Host, scheme: &[u8]) -> Result<(), Failure> {
    let mut rest = without_tabs_and_newlines(scheme);
    if rest.next().is_some_and(|c| c.is_ascii_alphabetic())
        && rest.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'))
    {
        return Ok(());
    }
    Err(component_error(
        host,
        "scheme",
        Some(MISSING_SCHEME_NON_RELATIVE_URL),
        &[],
    ))
}

/// `php_uri_parser_whatwg_host_validate`.
pub fn check_host(host: &mut dyn Host, name: &[u8]) -> Result<(), Failure> {
    // The whole host, before the hostname setter can stop at a delimiter.
    // A backslash is one only for special URLs, but opaque hosts must not
    // have it either.
    if name.iter().any(|c| matches!(c, b'/' | b'?' | b'#' | b'\\')) {
        return Err(component_error(
            host,
            "host",
            Some(HOST_INVALID_CODE_POINT),
            &[],
        ));
    }
    let stripped: Vec<u8> = without_tabs_and_newlines(name).collect();
    if stripped.first() != Some(&b'[') {
        // Not an IPv6 address: build() checks it. An empty host may be
        // valid, which depends on the scheme.
        return Ok(());
    }
    let arena = arena().ok_or(None::<Thrown>)?;
    arena
        .check_ipv6(&Input::new(&stripped))
        .map_err(|kind| component_error(host, "host", kind, &[]))
}

/// `php_uri_parser_whatwg_port_validate`.
pub fn check_port(host: &mut dyn Host, port: i64) -> Result<(), Failure> {
    let kind = match port {
        ..0 => PORT_INVALID,
        0..=65535 => return Ok(()),
        _ => PORT_OUT_OF_RANGE,
    };
    Err(component_error(host, "port", Some(kind), &[]))
}

// --- UrlBuilder::build() --------------------------------------------------------

/// The builder's properties: strings, the port as an int, null for what is
/// not set.
pub struct Components<'a> {
    pub scheme: &'a Value,
    pub username: &'a Value,
    pub password: &'a Value,
    pub host: &'a Value,
    pub port: &'a Value,
    pub path: &'a Value,
    pub query: &'a Value,
    pub fragment: &'a Value,
}

fn text(v: &Value) -> &[u8] {
    match v {
        Value::Str(s) => s.as_bytes(),
        _ => b"",
    }
}

fn is_text(v: &Value) -> bool {
    matches!(v, Value::Str(_))
}

/// The first of the username, password and port that is set, where the URL
/// can have none.
fn refuse_authority(
    host: &mut dyn Host,
    c: &Components<'_>,
    earlier: &[Value],
) -> Result<(), Failure> {
    let what = if !text(c.username).is_empty() {
        "username"
    } else if !text(c.password).is_empty() {
        "password"
    } else if matches!(c.port, Value::Int(_)) {
        "port"
    } else {
        return Ok(());
    };
    let message = format!("The specified URL cannot have {what}");
    Err(exception(host, &message, earlier.to_vec()))
}

/// `php_uri_parser_whatwg_get_special_scheme`: whether there is one.
fn is_special_scheme(scheme: &[u8]) -> bool {
    let scheme: Vec<u8> = without_tabs_and_newlines(scheme)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    matches!(
        &scheme[..],
        b"ws" | b"ftp" | b"wss" | b"http" | b"file" | b"https"
    )
}

/// `php_uri_parser_whatwg_build_from_zval`: the URL and the array of its
/// soft errors.
pub fn build(
    host: &mut dyn Host,
    base: Option<&Url>,
    c: &Components<'_>,
) -> Result<(Url, Value), Failure> {
    let mut errors = Vec::new();
    let url = match base {
        Some(base) if text(c.scheme).is_empty() => resolve_reference(host, base, c, &mut errors)?,
        _ => build_absolute(host, c.scheme, c, &mut errors)?,
    };
    Ok((url, list(errors)))
}

/// Writes a component and collects its soft errors.
fn build_component(
    host: &mut dyn Host,
    url: &mut Url,
    property: Property,
    value: &Value,
    errors: &mut Vec<Value>,
) -> Result<(), Failure> {
    let input = write(host, url, property, value, errors)?;
    fill_errors(host, url.arena(), &input, errors).map_err(Some)?;
    Ok(())
}

fn build_absolute(
    host: &mut dyn Host,
    scheme: &Value,
    c: &Components<'_>,
    errors: &mut Vec<Value>,
) -> Result<Url, Failure> {
    let mut url = arena()
        .and_then(|a| a.empty_url(is_special_scheme(text(scheme))))
        .ok_or_else(out_of_memory)?;
    build_component(host, &mut url, Property::Scheme, scheme, errors)?;
    // The host when it is given or a special scheme needs one (file allows
    // an empty one). Without a host the path can be opaque.
    if is_text(c.host) || url.is_special() {
        build_component(host, &mut url, Property::Host, c.host, errors)?;
    }
    if matches!(url.host_type(), None | Some(HostType::Empty)) || url.is_file() {
        refuse_authority(host, c, errors)?;
    }
    // After the host, which they need.
    build_component(host, &mut url, Property::Username, c.username, errors)?;
    build_component(host, &mut url, Property::Password, c.password, errors)?;
    build_component(host, &mut url, Property::Port, c.port, errors)?;
    build_path(host, &mut url, c, errors)?;
    build_component(host, &mut url, Property::Query, c.query, errors)?;
    build_component(host, &mut url, Property::Fragment, c.fragment, errors)?;
    Ok(url)
}

/// `php_uri_parser_whatwg_build_path`.
fn build_path(
    host: &mut dyn Host,
    url: &mut Url,
    c: &Components<'_>,
    errors: &mut Vec<Value>,
) -> Result<(), Failure> {
    let path = text(c.path);
    if url.host_type().is_some() || without_tabs_and_newlines(path).next() == Some(b'/') {
        return build_component(host, url, Property::Path, c.path, errors);
    }
    // The pathname setter cannot parse an opaque path. Parse it directly,
    // without the delimiters that would start a query or fragment.
    if path.iter().any(|b| matches!(b, b'?' | b'#')) {
        let none = Input::new(b"");
        return Err(write_failure(host, url.arena(), &none, "path", errors));
    }
    // The parser needs the delimiter that follows to encode the space right
    // before it.
    let delimiter: &[u8] = if !text(c.query).is_empty() {
        b"?"
    } else if !text(c.fragment).is_empty() {
        b"#"
    } else {
        b""
    };
    let input = Input::new(&[path, delimiter].concat());
    if !url.parse_into(None, &input, State::OpaquePath) {
        return Err(write_failure(host, url.arena(), &input, "path", errors));
    }
    fill_errors(host, url.arena(), &input, errors).map_err(Some)?;
    Ok(())
}

/// `php_uri_parser_whatwg_resolve_reference_from_zval`: a builder without a
/// scheme, against `base`.
fn resolve_reference(
    host: &mut dyn Host,
    base: &Url,
    c: &Components<'_>,
    errors: &mut Vec<Value>,
) -> Result<Url, Failure> {
    if is_text(c.host) {
        if base.has_opaque_path() {
            let kind = Some(MISSING_SCHEME_NON_RELATIVE_URL);
            return Err(component_error(host, "host", kind, errors));
        }
        // A new authority inherits only the scheme.
        let scheme = Value::str(base.text(Component::Scheme).unwrap_or_default());
        return build_absolute(host, &scheme, c, errors);
    }
    // Credentials and ports need an authority in the reference itself.
    refuse_authority(host, c, errors)?;

    let path = text(c.path);
    let first = path
        .iter()
        .position(|&b| !is_tab_or_newline(b))
        .unwrap_or(path.len());
    let no_path = first == path.len();
    let mut url = base.try_clone().ok_or_else(out_of_memory)?;
    if base.has_opaque_path() && no_path && (is_text(c.query) || !is_text(c.fragment)) {
        let what = if is_text(c.query) { "query" } else { "path" };
        let kind = Some(MISSING_SCHEME_NON_RELATIVE_URL);
        return Err(component_error(host, what, kind, errors));
    }
    // The base's fragment never stays.
    url.set_null(Component::Fragment);

    if !path.is_empty() {
        let input = reference_path(host, path, errors)?;
        // The parser must see a fragment to accept an opaque base. The real
        // one is written below.
        let input = if base.has_opaque_path() && no_path && is_text(c.fragment) {
            [&input[..], b"#"].concat()
        } else {
            input
        };
        let input = Input::new(&input);
        url.set_null(Component::Path);
        if !url.parse_into(Some(base), &input, path_state(base, &path[first..])) {
            return Err(write_failure(host, url.arena(), &input, "path", errors));
        }
        fill_errors(host, url.arena(), &input, errors).map_err(Some)?;
        if !no_path {
            url.set_null(Component::Query);
        }
    }
    if is_text(c.query) {
        build_component(host, &mut url, Property::Query, c.query, errors)?;
    }
    if is_text(c.fragment) {
        build_component(host, &mut url, Property::Fragment, c.fragment, errors)?;
    }
    Ok(url)
}

/// Relative paths are resolved against the base's directory. An absolute one
/// starts in a path state, so that its leading slashes cannot introduce a
/// new authority. `path` starts at its first character that counts.
fn path_state(base: &Url, path: &[u8]) -> State {
    let is_slash = |c: Option<&u8>| c == Some(&b'/') || (c == Some(&b'\\') && base.is_special());
    if base.has_opaque_path() || !is_slash(path.first()) {
        return State::NoScheme;
    }
    let second = without_tabs_and_newlines(&path[1..]).next();
    if base.is_file() && !matches!(second, Some(b'/' | b'\\')) {
        return State::File;
    }
    State::PathStart
}

/// The path with its delimiters encoded, so that they stay in it.
fn reference_path(
    host: &mut dyn Host,
    path: &[u8],
    errors: &mut Vec<Value>,
) -> Result<Vec<u8>, Failure> {
    let mut out = Vec::with_capacity(path.len());
    for (i, &b) in path.iter().enumerate() {
        match b {
            b'?' => out.extend_from_slice(b"%3F"),
            b'#' => {
                out.extend_from_slice(b"%23");
                let rest = path[i..].split(|&b| b == 0).next().unwrap_or_default();
                append_validation_error(host, errors, INVALID_URL_UNIT, rest).map_err(Some)?;
            }
            _ => out.push(b),
        }
    }
    Ok(out)
}
