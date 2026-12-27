use super::*;
use crate::test_support::TestHost;

/// The parsers a `uri_parser_class` option can name, and what they read.
#[test]
fn parsers_by_name() {
    assert_eq!(get_parser(None).unwrap().name(), "parse_url");
    assert!(get_parser(Some(b"uri\\rfc3986\\uri")).is_none());
    let mut host = TestHost::default();
    let text = b"https://%65x:p@%65x.com:12/%65";
    for name in ["parse_url", "Uri\\Rfc3986\\Uri", "Uri\\WhatWg\\Url"] {
        let parser = get_parser(Some(name.as_bytes())).unwrap();
        let Ok(uri) = parser.parse(&mut host, text, None, None, true) else {
            panic!("{name} parses it");
        };
        let read = |p, mode| match uri.read(p, mode) {
            Some(Value::Str(s)) => String::from_utf8_lossy(s.as_bytes()).into_owned(),
            Some(Value::Int(n)) => n.to_string(),
            Some(Value::Null) => "null".into(),
            _ => "failure".into(),
        };
        assert_eq!(read(Property::Port, ReadMode::Raw), "12");
        assert_eq!(read(Property::Path, ReadMode::Raw), "/%65");
        assert_eq!(read(Property::Host, ReadMode::NormalizedAscii), "ex.com");
        assert_eq!(read(Property::Query, ReadMode::Raw), "null");
        // Silence has no exception.
        assert!(matches!(
            parser.parse(&mut host, b"http://:x", None, None, true),
            Err(None)
        ));
    }
}

/// What the engine reads: null and empty components stay apart.
#[test]
fn structs() {
    let mut host = TestHost::default();
    let mut path = |name: &[u8], text: &[u8]| {
        let parser = get_parser(Some(name)).unwrap();
        parse_to_struct(&mut host, parser, text).map(|uri| (uri.port, uri.path, uri.query))
    };
    let some = |s: &str| Some(s.as_bytes().to_vec());
    let text = b"https://h:443?";
    assert_eq!(path(b"parse_url", text), Some((443, None, some(""))));
    assert_eq!(
        path(b"Uri\\Rfc3986\\Uri", text),
        Some((443, some(""), some("")))
    );
    assert_eq!(
        path(b"Uri\\WhatWg\\Url", text),
        Some((0, some("/"), some("")))
    );
    assert_eq!(path(b"Uri\\WhatWg\\Url", b"/x"), None);
}
