use super::*;
use crate::test_support::TestHost;

/// The parsers a `uri_parser_class` option can name, and what they read.
#[test]
fn parsers_by_name() {
    assert_eq!(get_parser(None).unwrap().name(), "parse_url");
    assert!(get_parser(Some(b"uri\\rfc3986\\uri")).is_none());
    let mut host = TestHost::default();
    let text = b"https://%65x:p@%65x.com:12/%65";
    for name in ["parse_url", "Uri\\Rfc3986\\Uri"] {
        let parser = get_parser(Some(name.as_bytes())).unwrap();
        let Ok(uri) = parser.parse(&mut host, text, None, None, true) else {
            panic!("{name} parses it");
        };
        let read = |p, mode| uri.read(p, mode).unwrap();
        assert_eq!(read(Property::Port, ReadMode::Raw), Value::Int(12));
        assert_eq!(read(Property::Path, ReadMode::Raw), Value::str("/%65"));
        assert_eq!(
            read(Property::Host, ReadMode::NormalizedAscii),
            Value::str("ex.com")
        );
        assert_eq!(read(Property::Query, ReadMode::Raw), Value::Null);
        // Silence has no exception.
        assert!(matches!(
            parser.parse(&mut host, b"http://:x", None, None, true),
            Err(None)
        ));
    }
}
