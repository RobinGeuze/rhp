//! php-src's ext/uri/php_uri_common.h and .c: what a URI parser provides
//! ([`UriParser`], C's `php_uri_parser` with its property handlers) and the
//! state of a URI object.

use std::any::Any;
use std::rc::Rc;

use rhp_values::{mem, ObjectHandle, Value};

use crate::zend::object_handlers;
use crate::{Host, Thrown};

pub const EXCEPTION_INVALID_URI: &str = "Uri\\InvalidUriException";
pub const ERROR: &str = "Uri\\UriError";

/// `php_uri_recomposition_mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecompositionMode {
    RawAscii,
    RawUnicode,
    NormalizedAscii,
}

/// `php_uri_component_read_mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadMode {
    Raw,
    NormalizedAscii,
    NormalizedUnicode,
}

/// `php_uri_property_name`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Scheme,
    Username,
    Password,
    Host,
    Port,
    Path,
    Query,
    Fragment,
}

impl Property {
    /// In the order of `uri_get_debug_properties`.
    pub const ALL: [Property; 8] = [
        Property::Scheme,
        Property::Username,
        Property::Password,
        Property::Host,
        Property::Port,
        Property::Path,
        Property::Query,
        Property::Fragment,
    ];

    /// `get_known_string_by_property_name`.
    pub fn name(self) -> &'static str {
        match self {
            Property::Scheme => "scheme",
            Property::Username => "username",
            Property::Password => "password",
            Property::Host => "host",
            Property::Port => "port",
            Property::Path => "path",
            Property::Query => "query",
            Property::Fragment => "fragment",
        }
    }

    pub fn by_name(name: &[u8]) -> Option<Property> {
        Property::ALL
            .into_iter()
            .find(|p| p.name().as_bytes() == name)
    }
}

/// Why a URI could not be made or changed: the exception, or `None` when
/// there is none to throw: the caller asked for silence, or memory_limit
/// was crossed and the engine raises that error next (php's
/// `zend_handle_delayed_oom`).
pub type Failure = Option<Thrown>;

/// `zend_throw_exception(class, message)`, unless the call failed for want
/// of memory (`handle_pending_oom`).
pub fn failure(class: &'static str, message: &str) -> Failure {
    (!mem::has_oom()).then(|| Thrown::error(class, message))
}

/// `php_uri_parser`.
pub trait UriParser: Sync {
    /// The class of its URIs, by which `uri_parser_class` options name it;
    /// "parse_url" is the parser behind parse_url().
    fn name(&self) -> &'static str;

    /// Parses `uri`, resolving it against `base` (a URI of the same
    /// parser). `errors`, when wanted, gets the array of errors, or stays
    /// `None` when there are none. With `silent` a failure has no
    /// exception.
    fn parse(
        &self,
        host: &mut dyn Host,
        uri: &[u8],
        base: Option<&dyn ParsedUri>,
        errors: Option<&mut Option<Value>>,
        silent: bool,
    ) -> Result<Box<dyn ParsedUri>, Failure>;
}

/// C's `void *uri` with the handlers of its parser. `destroy` is `Drop`.
pub trait ParsedUri: Any {
    /// `clone`: a deep copy; `None` past memory_limit.
    fn clone_uri(&self) -> Option<Box<dyn ParsedUri>>;

    /// `to_string`.
    fn recompose(&self, mode: RecompositionMode, exclude_fragment: bool) -> Option<Vec<u8>>;

    /// The property's `read` handler; `None` is FAILURE.
    fn read(&self, property: Property, mode: ReadMode) -> Option<Value>;

    /// The property's `write` handler: a string, an int (the port) or null.
    /// The parsers whose URIs have no class have none.
    fn write(
        &mut self,
        host: &mut dyn Host,
        property: Property,
        value: &Value,
    ) -> Result<(), Failure>;
}

/// `php_uri_object`'s URI: the payload of an object that is constructed or
/// unserialized.
struct UriObject(Rc<dyn ParsedUri>);

/// `Z_URI_OBJECT_P(zv)->uri`.
pub fn uri_of(h: &ObjectHandle) -> Option<Rc<dyn ParsedUri>> {
    object_handlers::payload_of::<UriObject>(h).map(|o| o.0.clone())
}

/// Give a new object its URI, which never changes after that.
pub fn set_uri(h: &ObjectHandle, uri: Box<dyn ParsedUri>) {
    object_handlers::set_payload(h, Rc::new(UriObject(Rc::from(uri))));
}
