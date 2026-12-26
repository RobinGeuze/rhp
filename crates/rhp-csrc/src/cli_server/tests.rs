use super::*;

#[test]
fn parses_a_request() {
    let mut p = HttpParser::new();
    assert!(p.at_request_start());
    let mut seen = Vec::new();
    let req = b"POST /a/b?x=1#f HTTP/1.1\r\nHost: h\r\nContent-Length: 3\r\n\r\nabc";
    let n = p.execute(req, &mut |e| {
        seen.push(format!("{e:?}"));
        true
    });
    assert_eq!(n, req.len());
    assert_eq!(p.method(), method::POST);
    assert_eq!(p.protocol_version(), 101);
    assert_eq!(method_str(method::NOT_IMPLEMENTED), "NOTIMPLEMENTED");
    assert_eq!(method_str(method::PATCH), "PATCH");
    let s = seen.join(" ");
    assert!(s.contains("Path([47, 97, 47, 98])"), "{s}");
    assert!(
        s.ends_with("Body([97, 98, 99], 101) MessageComplete(101)"),
        "{s}"
    );
    assert!(
        s.contains("Url([47, 97, 47, 98, 63, 120, 61, 49, 35, 102], 3)"),
        "{s}"
    );
}

/// Refusing the headers stops the parser before the body, and refusing a
/// piece of the body stops it there.
#[test]
fn a_refused_event_stops_the_parser() {
    let req = b"POST / HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc";
    for refuse_body in [false, true] {
        let mut p = HttpParser::new();
        let mut length = 0;
        let mut body = 0;
        let n = p.execute(req, &mut |e| match e {
            Event::HeadersComplete { content_length, .. } => {
                length = content_length;
                refuse_body
            }
            Event::Body(..) => {
                body += 1;
                false
            }
            _ => true,
        });
        assert!(n < req.len());
        assert_eq!((length, body), (3, refuse_body as i32));
    }
}

/// php 8.6 refuses a length that does not fit instead of wrapping around.
#[test]
fn stops_on_an_oversized_length() {
    for req in [
        &b"POST / HTTP/1.1\r\nContent-Length: 99999999999999999999\r\n\r\n"[..],
        b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nFFFFFFFFFFFFFFFFF\r\n",
    ] {
        assert!(HttpParser::new().execute(req, &mut |_| true) < req.len());
    }
}

#[test]
fn stops_on_a_malformed_request() {
    let mut p = HttpParser::new();
    let req = b"GET / XTTP/1.1\r\n\r\n";
    assert!(p.execute(req, &mut |_| true) < req.len());
}

#[test]
fn mime_table() {
    let m: Vec<_> = mime_types().collect();
    assert!(m.len() > 1000);
    assert!(m.contains(&(&b"css"[..], &b"text/css"[..])));
}
