//! php-src's ext/uri/uri_parser_php_parse_url.c: the parser behind
//! parse_url(), which streams and filter_var() use unless a
//! `uri_parser_class` option names another. No class has its URIs.

use rhp_values::Value;

use super::php_uri_common::{
    failure, Failure, ParsedUri, Property, ReadMode, RecompositionMode, UriParser,
    EXCEPTION_INVALID_URI,
};
use crate::ext::standard::url::{self, Url};
use crate::main::php_variables::raw_url_decode;
use crate::Host;

/// `php_uri_parser_php_parse_url`.
pub struct PhpParseUrl;

impl UriParser for PhpParseUrl {
    fn name(&self) -> &'static str {
        "parse_url"
    }

    fn parse(
        &self,
        _: &mut dyn Host,
        uri: &[u8],
        _: Option<&dyn ParsedUri>,
        _: Option<&mut Option<Value>>,
        silent: bool,
    ) -> Result<Box<dyn ParsedUri>, Failure> {
        match url::parse(uri) {
            Some(url) => Ok(Box::new(url)),
            None if silent => Err(None),
            None => Err(failure(
                EXCEPTION_INVALID_URI,
                "The specified URI is malformed",
            )),
        }
    }
}

impl ParsedUri for Url {
    fn clone_uri(&self) -> Option<Box<dyn ParsedUri>> {
        Some(Box::new(self.clone()))
    }

    /// (php has no such handler)
    fn recompose(&self, _: RecompositionMode, _: bool) -> Option<Vec<u8>> {
        None
    }

    fn read(&self, property: Property, mode: ReadMode) -> Option<Value> {
        let text = match property {
            Property::Scheme => &self.scheme,
            Property::Username => &self.user,
            Property::Password => &self.pass,
            Property::Host => &self.host,
            Property::Path => &self.path,
            Property::Query => &self.query,
            Property::Fragment => &self.fragment,
            Property::Port => {
                return Some(match self.port {
                    0 => Value::Null,
                    port => Value::Int(port.into()),
                })
            }
        };
        // decode_component
        Some(match (text, mode) {
            (None, _) => Value::Null,
            (Some(text), ReadMode::Raw) => Value::str(text),
            (Some(text), _) => Value::str(raw_url_decode(text)),
        })
    }

    /// (php has no such handler)
    fn write(&mut self, _: &mut dyn Host, _: Property, _: &Value) -> Result<(), Failure> {
        Err(None)
    }
}
