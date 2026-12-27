//! php-src's ext/uri/uri_parser_rfc3986.c: `Uri\Rfc3986\Uri`'s parser, over
//! the uriparser library (rhp-csrc).

use std::any::Any;
use std::cell::OnceCell;

use rhp_csrc::uriparser::sys::{
    URI_ERROR_ADDBASE_REL_BASE, URI_ERROR_SETHOST_PORT_SET, URI_ERROR_SETHOST_USERINFO_SET,
    URI_ERROR_SETPORT_HOST_NOT_SET, URI_ERROR_SETUSERINFO_HOST_NOT_SET, URI_ERROR_SYNTAX,
};
use rhp_csrc::uriparser::{is_well_formed, Component, HostKind, ParseError, Uri};
use rhp_values::Value;

use super::php_uri_common::{
    failure, Failure, ParsedUri, Property, ReadMode, RecompositionMode, UriParser, ERROR,
    EXCEPTION_INVALID_URI,
};
use crate::{Host, Thrown};

/// `php_uri_parser_rfc3986_uris`: the URI and, once something reads it, its
/// normalized form (`None`: the URI is normalized already). Only a fresh
/// copy is ever written to, so the cache stays right.
#[derive(Default)]
pub struct Uris {
    uri: Uri,
    normalized: OnceCell<Option<Uri>>,
}

impl From<Uri> for Uris {
    fn from(uri: Uri) -> Uris {
        Uris {
            uri,
            normalized: OnceCell::new(),
        }
    }
}

fn invalid(message: &str) -> Failure {
    failure(EXCEPTION_INVALID_URI, message)
}

impl Uris {
    /// `get_normalized_uri`; `None` past memory_limit.
    fn normalized(&self) -> Option<&Uri> {
        if self.normalized.get().is_none() {
            // (nothing else sets it meanwhile)
            let _ = self.normalized.set(self.uri.normalized().ok()?);
        }
        Some(self.normalized.get()?.as_ref().unwrap_or(&self.uri))
    }

    /// `get_uri_for_reading`.
    fn for_reading(&self, mode: ReadMode) -> Option<&Uri> {
        match mode {
            ReadMode::Raw => Some(&self.uri),
            ReadMode::NormalizedAscii | ReadMode::NormalizedUnicode => self.normalized(),
        }
    }

    /// `php_uri_parser_rfc3986_uri_type_read`: the case of
    /// `Uri\Rfc3986\UriType`.
    pub fn uri_type(&self) -> &'static str {
        if self.uri.scheme().is_some() {
            "Uri"
        } else if self.uri.host_text().is_some() {
            "NetworkPathReference"
        } else if self.uri.absolute_path() {
            "AbsolutePathReference"
        } else {
            "RelativePathReference"
        }
    }

    /// `php_uri_parser_rfc3986_host_type_read`: the case of
    /// `Uri\Rfc3986\UriHostType`.
    pub fn host_type(&self) -> Option<&'static str> {
        self.uri.host_kind().map(|kind| match kind {
            HostKind::Ip4 => "IpV4",
            HostKind::Ip6 => "IpV6",
            HostKind::IpFuture => "IpVFuture",
            HostKind::RegName => "RegisteredName",
        })
    }

    /// `php_uri_parser_rfc3986_userinfo_read`.
    pub fn userinfo(&self, mode: ReadMode) -> Option<Value> {
        self.for_reading(mode).map(|uri| string(uri.user_info()))
    }

    /// `php_uri_parser_rfc3986_*_write`.
    pub fn write_component(
        &mut self,
        component: Component,
        value: Option<&[u8]>,
    ) -> Result<(), Failure> {
        // An empty path is no path.
        let value = value.filter(|v| component != Component::Path || !v.is_empty());
        let Err(code) = self.uri.set(component, value) else {
            self.normalized.take();
            return Ok(());
        };
        let name = match component {
            Component::Scheme => "scheme",
            Component::UserInfo => "userinfo",
            Component::Host => "host",
            Component::Port => "port",
            Component::Path => "path",
            Component::Query => "query",
            Component::Fragment => "fragment",
        };
        Err(match code {
            URI_ERROR_SYNTAX => invalid(&format!("The specified {name} is malformed")),
            URI_ERROR_SETUSERINFO_HOST_NOT_SET => {
                invalid("Cannot set a userinfo without having a host")
            }
            URI_ERROR_SETPORT_HOST_NOT_SET => invalid("Cannot set a port without having a host"),
            URI_ERROR_SETHOST_PORT_SET => {
                invalid("Cannot remove the host from a URI that has a port")
            }
            URI_ERROR_SETHOST_USERINFO_SET => {
                invalid("Cannot remove the host from a URI that has a userinfo")
            }
            // Only for want of memory.
            _ => failure(ERROR, &format!("Failed to update the {name}")),
        })
    }
}

/// A component as a string, or null.
fn string(text: Option<&[u8]>) -> Value {
    text.map_or(Value::Null, Value::str)
}

/// `port_str_to_zend_long_checked`: digits, which uriparser has checked;
/// -1 past PHP_INT_MAX.
fn port_number(text: &[u8]) -> i64 {
    text.iter()
        .try_fold(0i64, |n, c| {
            n.checked_mul(10)?
                .checked_add(i64::from(c.wrapping_sub(b'0')))
        })
        .unwrap_or(-1)
}

/// `php_uri_parser_rfc3986_path_read`.
fn path(uri: &Uri) -> Vec<u8> {
    let mut out = Vec::new();
    let mut segments = uri.path_segments();
    if let Some(first) = segments.next() {
        if uri.absolute_path() || uri.has_host() {
            out.push(b'/');
        }
        out.extend_from_slice(first);
        for segment in segments {
            out.push(b'/');
            out.extend_from_slice(segment);
        }
    } else if uri.absolute_path() {
        out.push(b'/');
    }
    out
}

impl ParsedUri for Uris {
    fn clone_uri(&self) -> Option<Box<dyn ParsedUri>> {
        let uri = self.uri.try_clone().ok()?;
        Some(Box::new(Uris::from(uri)))
    }

    fn recompose(&self, mode: RecompositionMode, exclude_fragment: bool) -> Option<Vec<u8>> {
        let uri = match mode {
            RecompositionMode::RawAscii | RecompositionMode::RawUnicode => &self.uri,
            RecompositionMode::NormalizedAscii => self.normalized()?,
        };
        let mut out = uri.recompose()?;
        if exclude_fragment {
            if let Some(at) = out.iter().rposition(|&c| c == b'#') {
                out.truncate(at);
            }
        }
        Some(out)
    }

    fn read(&self, property: Property, mode: ReadMode) -> Option<Value> {
        let uri = self.for_reading(mode)?;
        Some(match property {
            Property::Scheme => string(uri.scheme()),
            Property::Username => string(uri.user_info().map(|info| {
                let end = info.iter().position(|&c| c == b':');
                &info[..end.unwrap_or(info.len())]
            })),
            Property::Password => string(uri.user_info().map(|info| {
                let colon = info.iter().position(|&c| c == b':');
                colon.map_or(&b""[..], |at| &info[at + 1..])
            })),
            Property::Host => match (uri.host_text(), uri.host_kind()) {
                (Some(host), Some(HostKind::Ip6 | HostKind::IpFuture)) => {
                    Value::str([&b"["[..], host, b"]"].concat())
                }
                (host, _) => string(host),
            },
            Property::Port => match uri.port_text() {
                Some(text) if !text.is_empty() => Value::Int(port_number(text)),
                _ => Value::Null,
            },
            Property::Path => Value::str(path(uri)),
            Property::Query => string(uri.query()),
            Property::Fragment => string(uri.fragment()),
        })
    }

    fn write(
        &mut self,
        _: &mut dyn Host,
        property: Property,
        value: &Value,
    ) -> Result<(), Failure> {
        let component = match property {
            Property::Scheme => Component::Scheme,
            Property::Host => Component::Host,
            Property::Port => Component::Port,
            Property::Path => Component::Path,
            Property::Query => Component::Query,
            Property::Fragment => Component::Fragment,
            // (no handler; the class has withUserInfo() instead)
            Property::Username | Property::Password => {
                return Err(Some(Thrown::error(
                    "Error",
                    format!(
                        "Cannot modify readonly property {}::${}",
                        Rfc3986.name(),
                        property.name()
                    ),
                )))
            }
        };
        write_value(self, component, value)
    }
}

/// [`Uris::write_component`] of a string, an int (the port) or null.
pub fn write_value(uris: &mut Uris, component: Component, value: &Value) -> Result<(), Failure> {
    match value {
        Value::Str(s) => uris.write_component(component, Some(s.as_bytes())),
        Value::Int(n) => uris.write_component(component, Some(n.to_string().as_bytes())),
        _ => uris.write_component(component, None),
    }
}

/// The error of a failed parse or resolution.
fn parse_failure(e: ParseError) -> Failure {
    match e {
        ParseError::Parse(URI_ERROR_SYNTAX) => invalid("The specified URI is malformed"),
        ParseError::AddBase(URI_ERROR_ADDBASE_REL_BASE) => {
            invalid("The specified base URI must be absolute")
        }
        // Only for want of memory.
        ParseError::AddBase(_) => failure(
            ERROR,
            "Failed to resolve the specified URI against the base URI",
        ),
        ParseError::Parse(_) | ParseError::MakeOwner(_) => {
            failure(ERROR, "Failed to parse the specified URI")
        }
    }
}

/// `php_uri_parser_rfc3986_parse_ex`.
fn parse_ex(uri: &[u8], base: Option<&Uris>) -> Result<Uris, Failure> {
    let uri = Uri::parse(uri, base.map(|b| &b.uri)).map_err(parse_failure)?;
    if uri.port_text().is_some_and(|port| port_number(port) == -1) {
        return Err(invalid("The port is out of range"));
    }
    Ok(uri.into())
}

/// `php_uri_parser_rfc3986`.
pub struct Rfc3986;

impl UriParser for Rfc3986 {
    fn name(&self) -> &'static str {
        "Uri\\Rfc3986\\Uri"
    }

    fn parse(
        &self,
        _: &mut dyn Host,
        uri: &[u8],
        base: Option<&dyn ParsedUri>,
        _: Option<&mut Option<Value>>,
        silent: bool,
    ) -> Result<Box<dyn ParsedUri>, Failure> {
        match parse_ex(uri, base.and_then(uris)) {
            Ok(uris) => Ok(Box::new(uris)),
            Err(_) if silent => Err(None),
            Err(e) => Err(e),
        }
    }
}

/// A URI of this parser.
pub fn uris(uri: &dyn ParsedUri) -> Option<&Uris> {
    (uri as &dyn Any).downcast_ref()
}

/// `php_uri_parser_rfc3986_*_validate`, for `UriBuilder`'s setters.
pub fn validate(component: Component, value: &[u8]) -> bool {
    is_well_formed(component, value)
}

/// The arguments of [`build`], in the order of the builder's properties:
/// strings, the port as an int, null for what is not set.
pub struct Components<'a> {
    pub scheme: &'a Value,
    pub userinfo: &'a Value,
    pub host: &'a Value,
    pub port: &'a Value,
    pub path: &'a Value,
    pub query: &'a Value,
    pub fragment: &'a Value,
}

/// `php_uri_parser_rfc3986_build_from_zval`.
pub fn build(base: Option<&Uris>, c: &Components<'_>) -> Result<Uris, Failure> {
    if let Value::Str(path) = c.path {
        let path = path.as_bytes();
        // The first segment of the path must not contain ":" if the URI
        // does not contain a scheme. (php's loop over a C string: a NUL,
        // which no setter lets in, ends it too.)
        let mut first = path.iter().take_while(|&&b| b != 0 && b != b'/');
        if matches!(c.scheme, Value::Null) && first.any(|&b| b == b':') {
            return Err(invalid(
                "The path must not begin with \":\" when the URI does not contain a scheme",
            ));
        }
        if matches!(c.host, Value::Null) && path.starts_with(b"//") {
            return Err(invalid(
                "The path must not begin with \"//\" when the URI does not contain a host",
            ));
        }
    }
    let mut uris = Uris::default();
    // The userinfo and the port after the host they need.
    for (component, value) in [
        (Component::Scheme, c.scheme),
        (Component::Host, c.host),
        (Component::UserInfo, c.userinfo),
        (Component::Port, c.port),
        (Component::Path, c.path),
        (Component::Query, c.query),
        (Component::Fragment, c.fragment),
    ] {
        write_value(&mut uris, component, value)?;
    }
    match base {
        Some(base) => Ok(uris.uri.resolve(&base.uri).map_err(parse_failure)?.into()),
        None => Ok(uris),
    }
}
