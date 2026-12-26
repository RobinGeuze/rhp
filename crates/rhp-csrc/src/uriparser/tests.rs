use std::mem::{offset_of, size_of};

use super::sys::*;
use super::*;

#[test]
fn layout_is_the_c_compilers() {
    let want = [
        size_of::<UriUriA>(),
        offset_of!(UriUriA, scheme),
        offset_of!(UriUriA, user_info),
        offset_of!(UriUriA, host_text),
        offset_of!(UriUriA, host_data.ip4),
        offset_of!(UriUriA, host_data.ip6),
        offset_of!(UriUriA, host_data.ip_future),
        offset_of!(UriUriA, port_text),
        offset_of!(UriUriA, path_head),
        offset_of!(UriUriA, query),
        offset_of!(UriUriA, fragment),
        offset_of!(UriUriA, absolute_path),
        offset_of!(UriUriA, owner),
        offset_of!(UriUriA, reserved),
        size_of::<UriPathSegmentA>(),
        offset_of!(UriPathSegmentA, next),
        size_of::<UriMemoryManager>(),
        offset_of!(UriMemoryManager, free),
        URI_SUCCESS as usize,
        URI_TRUE as usize,
        URI_ERROR_SYNTAX as usize,
        URI_ERROR_MALLOC as usize,
        URI_ERROR_ADDBASE_REL_BASE as usize,
        URI_ERROR_SETUSERINFO_HOST_NOT_SET as usize,
        URI_ERROR_SETPORT_HOST_NOT_SET as usize,
        URI_ERROR_SETHOST_USERINFO_SET as usize,
        URI_ERROR_SETHOST_PORT_SET as usize,
        URI_NORMALIZED as usize,
        URI_RESOLVE_STRICTLY as usize,
    ];
    let mut got = [usize::MAX; 29];
    // SAFETY: the C writes 29 values.
    unsafe { rhp_uriparser_layout(got.as_mut_ptr()) };
    assert_eq!(got, want);
}

/// The text a URI was made from may go away.
#[test]
fn a_uri_owns_its_text() {
    let base_text = b"HTTP://u:p@Example.com:80/a/b?q#f".to_vec();
    let base = Uri::parse(&base_text, None).unwrap();
    drop(base_text);
    let rel_text = b"../c/%7e?x".to_vec();
    let resolved = Uri::parse(&rel_text, Some(&base)).unwrap();
    let copy = resolved.try_clone().unwrap();
    drop((rel_text, base));
    let normal = resolved.normalized().unwrap().unwrap();
    drop(resolved);
    assert_eq!(
        copy.recompose().unwrap(),
        b"HTTP://u:p@Example.com:80/c/%7e?x"
    );
    assert_eq!(
        normal.recompose().unwrap(),
        b"http://u:p@example.com:80/c/~?x"
    );
    assert!(normal.normalized().unwrap().is_none());
}

#[test]
fn a_refused_change_leaves_the_uri_usable() {
    let mut uri = Uri::parse(b"//h:1/p", None).unwrap();
    assert_eq!(
        uri.set(Component::Path, Some(b"a b")),
        Err(URI_ERROR_SYNTAX)
    );
    assert_eq!(
        uri.set(Component::Host, None),
        Err(URI_ERROR_SETHOST_PORT_SET)
    );
    uri.set(Component::Host, Some(b"[::1]")).unwrap();
    uri.set(Component::Query, Some(b"")).unwrap();
    assert_eq!(uri.host_kind(), Some(HostKind::Ip6));
    assert!(uri.recompose().unwrap().ends_with(b":1/p?"));
    assert_eq!(
        Uri::parse(b"x", Some(&uri)).err(),
        Some(ParseError::AddBase(URI_ERROR_ADDBASE_REL_BASE))
    );
}

/// An allocation past memory_limit is reported, by uriparser and to the
/// engine. (Without the counting allocator only large blocks reach it.)
#[test]
fn an_allocation_that_fails_is_reported() {
    use rhp_values::mem;
    std::thread::spawn(|| {
        let text = [&b"http://EXAMPLE.com/a/../?"[..], &vec![b'q'; 8 << 20]].concat();
        let mut uri = Uri::parse(&text, None).unwrap();
        mem::begin_request();
        mem::force_limit(2 * mem::CHUNK_SIZE);
        assert_eq!(uri.try_clone().err(), Some(URI_ERROR_MALLOC));
        assert_eq!(uri.normalized().err(), Some(URI_ERROR_MALLOC));
        assert_eq!(
            Uri::parse(&text, None).err(),
            Some(ParseError::MakeOwner(URI_ERROR_MALLOC))
        );
        assert_eq!(
            uri.set(Component::Query, Some(&text[25..])),
            Err(URI_ERROR_MALLOC)
        );
        assert!(mem::has_oom());
        mem::end_request();
        assert_eq!(uri.scheme(), Some(&b"http"[..]));
    })
    .join()
    .unwrap();
}
