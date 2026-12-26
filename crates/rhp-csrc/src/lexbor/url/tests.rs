use super::*;

fn errors(text: &str) -> (bool, Vec<(usize, String)>) {
    let arena = Arena::new().unwrap();
    let input = Input::new(text.as_bytes());
    let ok = arena.parse(&input, None).is_some();
    let mut errors = Vec::new();
    let _: Result<(), ()> = arena.take_errors(&input, |e| {
        errors.push((e.kind, String::from_utf8_lossy(&e.context).into_owned()));
        Ok(true)
    });
    (ok, errors)
}

fn text(url: &Url) -> String {
    String::from_utf8(url.serialize(false, false)).unwrap()
}

/// uri_parser_whatwg.rs names lexbor's error types by number.
#[test]
fn error_types() {
    // SAFETY: returns a constant.
    assert_eq!(unsafe { sys::rhp_url_error_types() }, 29);
}

/// Contexts from the input, from the parser's copy without tabs and from
/// the arena.
#[test]
fn error_contexts() {
    assert_eq!(errors("https://example.com/"), (true, vec![]));
    assert_eq!(
        errors(" https:/a.b/"),
        (
            true,
            vec![
                (19, " https:/a.b/".into()),
                (20, "/a.b/".into()),
                (20, "/a.b/".into())
            ]
        )
    );
    assert_eq!(
        errors("ht\ttps:/a.b/"),
        (
            true,
            vec![
                (19, "\ttps:/a.b/".into()),
                (20, "/a.b/".into()),
                (20, "/a.b/".into())
            ]
        )
    );
    assert_eq!(
        errors("https://1.2.3.400/"),
        (false, vec![(8, "400".into())])
    );
    // A NUL ends it.
    assert_eq!(errors("https://a b\0c/"), (false, vec![(2, " b".into())]));
}

/// A URL keeps its arena; a copy does not change with the original.
#[test]
fn urls_own_their_text() {
    let mut a = {
        let arena = Arena::new().unwrap();
        arena
            .parse(
                &Input::new("https://u:p@b\u{fc}cher.de:81/a?b#c".as_bytes()),
                None,
            )
            .unwrap()
    };
    let b = a.try_clone().unwrap();
    assert!(a.set(Component::Host, &Input::new(b"[::1]")));
    assert!(a.set_port(None));
    assert!(a.set(Component::Query, &Input::new(b"")));
    assert_eq!(text(&a), "https://u:p@[::1]/a#c");
    assert_eq!(a.host_type(), Some(HostType::Ipv6));
    assert_eq!(text(&b), "https://u:p@xn--bcher-kva.de:81/a?b#c");
    assert_eq!(b.host(true), "b\u{fc}cher.de".as_bytes());
    assert_eq!(b.port(), Some(81));
    assert_eq!(b.text(Component::Username), Some(&b"u"[..]));
    assert_eq!(a.text(Component::Query), None);
    let c = a.arena().parse(&Input::new(b"../x"), Some(&b)).unwrap();
    drop((a, b));
    assert_eq!(text(&c), "https://u:p@xn--bcher-kva.de:81/x");
}

#[test]
fn percent_encoding() {
    let arena = Arena::new().unwrap();
    let encode = |set| String::from_utf8(arena.percent_encode(b"a/ %", set).unwrap()).unwrap();
    assert_eq!(encode(EncodeSet::Path), "a/%20%25");
    assert_eq!(encode(EncodeSet::PathSegment), "a%2F%20%25");
    assert_eq!(encode(EncodeSet::Form), "a%2F+%25");
    assert_eq!(arena.percent_encode(b"", EncodeSet::Query), Some(vec![]));
    assert_eq!(arena.check_ipv6(&Input::new(b"[::1]")), Ok(()));
    assert_eq!(arena.check_ipv6(&Input::new(b"[::1")), Err(Some(9)));
}
