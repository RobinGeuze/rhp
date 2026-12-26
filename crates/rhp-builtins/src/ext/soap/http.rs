//! ext/soap/php_http.c: a client's HTTP requests.

use digest::Digest;
use rhp_values::{conv, mem, ArrayKey, ObjectHandle, PhpArray, Value};

use super::encoding::{c_cut, R};
use super::sdl::context_option;
use super::*;
use crate::ext::openssl::xp_ssl;
use crate::ext::standard::base64::base64_encode;
use crate::ext::standard::string::to_hex;
use crate::ext::uri::{self, PhpUri};
use crate::main::streams::plain_wrapper::FdStream;
use crate::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER};
use crate::main::streams::xp_socket::{self, Opened};
use crate::{Host, Thrown};

const HEADER_LINE: usize = 8192;

/// soap_smart_str_append_header_value
fn append_header_value(host: &mut dyn Host, dest: &mut Vec<u8>, value: &[u8], name: &str) -> R<()> {
    let end = value.iter().position(|b| matches!(b, b'\r' | b'\n'));
    dest.extend_from_slice(&value[..end.unwrap_or(value.len())]);
    if end.is_some() {
        let msg = format!("Header {name} value contains newline characters and has been truncated");
        host.docref_diagnostic(2, msg.as_bytes())?;
    }
    Ok(())
}

fn basic(headers: &mut Vec<u8>, name: &str, login: &[u8], password: &Value) {
    let mut auth = [login, b":"].concat();
    if let Value::Str(p) = password {
        auth.extend_from_slice(p.as_bytes());
    }
    headers.extend_from_slice(name.as_bytes());
    headers.extend_from_slice(b": Basic ");
    headers.extend_from_slice(&base64_encode(&auth));
    headers.extend_from_slice(b"\r\n");
}

/// Proxy HTTP Authentication
pub(super) fn proxy_authentication(this: &ObjectHandle, headers: &mut Vec<u8>) -> bool {
    let Value::Str(login) = client_prop(this, "_proxy_login") else {
        return false;
    };
    let password = client_prop(this, "_proxy_password");
    basic(headers, "Proxy-Authorization", login.as_bytes(), &password);
    true
}

/// HTTP Authentication
pub(super) fn basic_authentication(this: &ObjectHandle, headers: &mut Vec<u8>) -> bool {
    let Value::Str(login) = client_prop(this, "_login") else {
        return false;
    };
    if matches!(client_prop(this, "_use_digest"), Value::Bool(true)) {
        return false;
    }
    let password = client_prop(this, "_password");
    basic(headers, "Authorization", login.as_bytes(), &password);
    true
}

fn add_header(
    s: &[u8],
    has_authorization: bool,
    has_proxy_authorization: bool,
    has_cookies: bool,
    headers: &mut Vec<u8>,
) {
    for line in c_cut(s).split(|b| matches!(b, b'\r' | b'\n')) {
        let start = line.iter().position(|b| !matches!(b, b' ' | b'\t'));
        let line = &line[start.unwrap_or(line.len())..];
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let name = &line[..colon];
        let end = name.iter().position(|b| matches!(b, b' ' | b'\t'));
        let name = &name[..end.unwrap_or(colon)];
        // skip some predefined headers
        let is = |n: &str| name.eq_ignore_ascii_case(n.as_bytes());
        if is("host")
            || is("connection")
            || is("user-agent")
            || is("content-length")
            || is("content-type")
            || (has_cookies && is("cookie"))
            || (has_authorization && is("authorization"))
            || (has_proxy_authorization && is("proxy-authorization"))
        {
            continue;
        }
        headers.extend_from_slice(line);
        headers.extend_from_slice(b"\r\n");
    }
}

/// Additional HTTP headers
pub(super) fn http_context_headers(
    host: &dyn Host,
    context: Option<&Value>,
    has_authorization: bool,
    has_proxy_authorization: bool,
    has_cookies: bool,
    headers: &mut Vec<u8>,
) {
    let header = context.and_then(|c| context_option(host, c, b"http", b"header"));
    let mut add = |v: &Value| {
        if let Value::Str(s) = v {
            add_header(
                s.as_bytes(),
                has_authorization,
                has_proxy_authorization,
                has_cookies,
                headers,
            );
        }
    };
    match header {
        Some(Value::Array(a)) => a.values().for_each(add),
        Some(v) => add(&v),
        None => {}
    }
}

/// An `Err` of a warning's handler after the connection is done.
type Connected = Option<Value>;

fn host_port(uri: &PhpUri, default: i64) -> Vec<u8> {
    let mut out = uri.host.clone().unwrap_or_default();
    if uri.port != default {
        out.extend_from_slice(format!(":{}", uri.port).as_bytes());
    }
    out
}

fn http_connect(
    host: &mut dyn Host,
    this: &ObjectHandle,
    uri: &PhpUri,
    use_ssl: bool,
    context: Option<&Value>,
    use_proxy: &mut bool,
) -> R<Connected> {
    let level = crate::main::ini::error_reporting_level();
    // E_WARNING, E_NOTICE, E_USER_WARNING, E_USER_NOTICE
    crate::main::ini::set_error_reporting_level(level & !(2 | 8 | 512 | 1024));
    let r = connect(host, this, uri, use_ssl, context, use_proxy);
    crate::main::ini::set_error_reporting_level(level);
    r
}

fn connect(
    host: &mut dyn Host,
    this: &ObjectHandle,
    uri: &PhpUri,
    use_ssl: bool,
    context: Option<&Value>,
    use_proxy: &mut bool,
) -> R<Connected> {
    let uri_host = uri.host.clone().unwrap_or_default();
    let (name, port) = match (
        client_prop(this, "_proxy_host"),
        client_prop(this, "_proxy_port"),
    ) {
        (Value::Str(h), Value::Int(p)) => {
            *use_proxy = true;
            (h.as_bytes().to_vec(), p)
        }
        _ => (uri_host.clone(), uri.port),
    };
    let timeout = match client_prop(this, "_connection_timeout") {
        Value::Int(n) if n > 0 => (n, 0),
        _ => (xp_socket::default_socket_timeout(host), 0),
    };
    let method = client_prop(this, "_ssl_method");
    let protocol = if use_ssl && !*use_proxy {
        match method {
            Value::Int(SOAP_SSL_METHOD_TLS) => "tls",
            Value::Int(SOAP_SSL_METHOD_SSLV2) => "sslv2",
            Value::Int(SOAP_SSL_METHOD_SSLV3) => "sslv3",
            _ => "ssl",
        }
    } else {
        "tcp"
    };
    let address = [
        protocol.as_bytes(),
        b"://",
        c_cut(&name),
        format!(":{}", port as i32).as_bytes(),
    ]
    .concat();
    let ctx = context.cloned().unwrap_or(Value::Null);
    let fname = running(host);
    let fname = fname.as_str();
    let opened = xp_socket::xport_client(host, fname, &address, true, false, timeout, &ctx)?;
    let mut stream = match opened {
        Opened::Ok(s) => *s,
        Opened::Fail {
            text, allocated, ..
        } => {
            if allocated {
                host.consume_resource_ids(1);
            }
            let t = text.as_deref().unwrap_or("Unspecified error");
            let msg = format!("connect() failed: {t}");
            let e = StreamError::warning(Code::ConnectFailed, NO_WRAPPER, msg);
            stream_errors::add(host, fname, e)?;
            return Ok(None);
        }
    };
    crate::flush_stream_diags(host, fname)?;

    // SSL & proxy
    if *use_proxy && use_ssl {
        // Set peer_name or name verification will try to use the proxy server name
        if let Some(c) = context {
            if context_option(host, c, b"ssl", b"peer_name").is_none() {
                let v = Value::str(uri_host.clone());
                host.stream_context_set_option(c, b"ssl", b"peer_name", v);
            }
        }
        let mut headers = b"CONNECT ".to_vec();
        headers.extend_from_slice(&uri_host);
        headers.extend_from_slice(format!(":{} HTTP/1.1\r\nHost: ", uri.port).as_bytes());
        headers.extend_from_slice(&host_port(uri, 80));
        headers.extend_from_slice(b"\r\n");
        proxy_authentication(this, &mut headers);
        headers.extend_from_slice(b"\r\n");
        if stream.write(&headers) != Some(headers.len())
            || read_headers(|| stream.gets(Some(HEADER_LINE))).is_none()
        {
            return Ok(None);
        }
        // if a stream is created without encryption, check to see if SSL method
        // parameter is specified and use proper encryption method
        let method = match method {
            Value::Int(SOAP_SSL_METHOD_SSLV2) => 1 << 1 | 1,
            Value::Int(SOAP_SSL_METHOD_SSLV3) => xp_ssl::SSLV3_CLIENT,
            Value::Int(SOAP_SSL_METHOD_SSLV23) => xp_ssl::SSLV23_CLIENT,
            Value::Int(_) => xp_ssl::TLS_ANY_CLIENT,
            _ => xp_ssl::SSLV23_CLIENT,
        };
        let ok = xp_ssl::crypto_on_connect(host, &mut stream, context, method);
        let flushed = crate::flush_stream_diags(host, fname);
        if !ok? {
            flushed?;
            return Ok(None);
        }
        flushed?;
    }
    Ok(Some(register(host, stream, &ctx)))
}

fn register(host: &mut dyn Host, stream: FdStream, ctx: &Value) -> Value {
    xp_socket::register_stream(host, stream, ctx, None)
}

/// The method php's messages name.
fn running(host: &mut dyn Host) -> String {
    let t = host.docref_text(b"");
    let t = String::from_utf8_lossy(&t).into_owned();
    t.trim_end_matches("(): ").to_string()
}

fn in_domain(host: &[u8], domain: &[u8]) -> bool {
    if domain.first() == Some(&b'.') {
        host.ends_with(domain)
    } else {
        host == domain
    }
}

fn fault(host: &mut dyn Host, this: &ObjectHandle, msg: &str) -> R<Option<Value>> {
    add_soap_fault(host, this, Some("HTTP"), Some(msg.as_bytes()))?;
    Ok(None)
}

fn uri_parser(class: Option<&[u8]>) -> R<&'static dyn uri::UriParser> {
    uri::get_parser(class).ok_or_else(|| {
        Thrown::error(
            "ValueError",
            "SoapClient::__doRequest(): Argument #6 ($uriParserClass) must be a valid URI parser name",
        )
    })
}

/// Forget the connection; the stream closes unless `keep_url` is ...
fn close(host: &mut dyn Host, this: &ObjectHandle, stream: &Value, forget_url: bool) {
    set_client_prop(host, this, "httpsocket", Value::Null);
    host.stream_close(stream);
    if forget_url {
        set_client_prop(host, this, "httpurl", Value::Null);
    }
    set_client_prop(host, this, "_use_proxy", Value::Null);
}

fn text(a: &PhpArray, key: &str) -> Option<Vec<u8>> {
    match a.get(&ArrayKey::from_bytes(key.as_bytes())) {
        Some(Value::Str(s)) => Some(s.as_bytes().to_vec()),
        _ => None,
    }
}

fn md5_hex(parts: &[&[u8]]) -> Vec<u8> {
    let mut m = md5::Md5::new();
    for p in parts {
        m.update(p);
    }
    to_hex(&m.finalize())
}

/// The path and the query, as in the request line.
fn path_and_query(uri: &PhpUri) -> Vec<u8> {
    let mut out = uri.path.clone().unwrap_or_else(|| b"/".to_vec());
    if let Some(q) = &uri.query {
        out.push(b'?');
        out.extend_from_slice(q);
    }
    out
}

/// The `Authorization: Digest` header.
fn digest_header(
    host: &mut dyn Host,
    this: &ObjectHandle,
    uri: &PhpUri,
    login: &[u8],
    mut digest: PhpArray,
) -> R<Vec<u8>> {
    let mut nonce = [0u8; 16];
    let random = host.call_callable(&Value::str("random_bytes"), &[Value::Int(16)])?;
    if let Value::Str(s) = &random {
        nonce.copy_from_slice(&s.as_bytes()[..16]);
    }
    let cnonce = &to_hex(&nonce)[..8];
    let key = ArrayKey::from_bytes(b"nc");
    let n = match digest.get(&key) {
        Some(Value::Int(n)) => n.wrapping_add(1),
        _ => 1,
    };
    digest.insert(key, Value::Int(n));
    let nc = format!("{n:08}");
    let nc = &nc.as_bytes()[..8];

    let get = |k: &str| text(&digest, k);
    let (realm, sent_nonce, qop) = (get("realm"), get("nonce"), get("qop"));
    let (opaque, algorithm) = (get("opaque"), get("algorithm"));
    let password = match client_prop(this, "_password") {
        Value::Str(p) => p.as_bytes().to_vec(),
        _ => Vec::new(),
    };
    let or_empty = |v: &Option<Vec<u8>>| v.clone().unwrap_or_default();
    let mut ha1 = md5_hex(&[login, b":", &or_empty(&realm), b":", &password]);
    if algorithm
        .as_ref()
        .is_some_and(|a| a.eq_ignore_ascii_case(b"md5-sess"))
    {
        ha1 = md5_hex(&[&ha1, b":", &or_empty(&sent_nonce), b":", cnonce]);
    }
    let target = path_and_query(uri);
    let ha2 = md5_hex(&[b"POST:", &target]);
    let mut parts = vec![ha1, b":".to_vec(), or_empty(&sent_nonce), b":".to_vec()];
    if qop.is_some() {
        // TODO: Support for qop=auth-int
        parts.push([nc, b":", cnonce, b":auth:"].concat());
    }
    parts.push(ha2);
    let response = md5_hex(&parts.iter().map(|p| &p[..]).collect::<Vec<_>>());

    let mut out = [b"Authorization: Digest username=\"", login].concat();
    let mut field = |name: &str, v: &[u8]| {
        out.extend_from_slice(b"\", ");
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b"=\"");
        out.extend_from_slice(v);
    };
    if let Some(v) = &realm {
        field("realm", v);
    }
    if let Some(v) = &sent_nonce {
        field("nonce", v);
    }
    let mut full = target;
    if let Some(f) = &uri.fragment {
        full.push(b'#');
        full.extend_from_slice(f);
    }
    field("uri", &full);
    if qop.is_some() {
        field(
            &format!("qop=auth, nc={}, cnonce", String::from_utf8_lossy(nc)),
            cnonce,
        );
    }
    field("response", &response);
    if let Some(v) = &opaque {
        field("opaque", v);
    }
    if let Some(v) = &algorithm {
        field("algorithm", v);
    }
    out.extend_from_slice(b"\"\r\n");
    set_client_prop(host, this, "_digest", Value::Array(digest));
    Ok(out)
}

/// The `WWW-Authenticate: Digest` header's fields.
fn parse_digest(auth: &[u8]) -> Option<PhpArray> {
    let s = auth;
    let mut i = b"Digest".len();
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let mut out: Option<PhpArray> = None;
    while i < s.len() {
        while at(i) == b' ' {
            i += 1;
        }
        let name = i;
        while i < s.len() && at(i) != b'=' {
            i += 1;
        }
        if at(i) != b'=' {
            continue;
        }
        let name = &s[name..i];
        i += 1;
        let val;
        if at(i) == b'"' {
            i += 1;
            val = i;
            while i < s.len() && at(i) != b'"' {
                i += 1;
            }
        } else {
            val = i;
            while i < s.len() && !matches!(at(i), b' ' | b',') {
                i += 1;
            }
        }
        let val = &s[val..i];
        if i < s.len() {
            if at(i) != b',' {
                i += 1;
                while i < s.len() && at(i) != b',' {
                    i += 1;
                }
            }
            if i < s.len() {
                i += 1;
            }
        }
        out.get_or_insert_with(PhpArray::new)
            .insert(ArrayKey::from_bytes(name), Value::str(val));
    }
    out
}

/// The `Cookie:` header.
fn cookies_header(
    host: &mut dyn Host,
    cookies: &PhpArray,
    uri: &PhpUri,
    use_ssl: bool,
    headers: &mut Vec<u8>,
) -> R<()> {
    let path = uri.path.as_deref().unwrap_or(b"/");
    let name = uri.host.as_deref().unwrap_or(b"");
    headers.extend_from_slice(b"Cookie: ");
    let mut first = true;
    for (key, data) in cookies.iter() {
        let (ArrayKey::Str(key), Value::Array(data)) = (key, data) else {
            continue;
        };
        let field = |i: i64| match data.get(&ArrayKey::Int(i)) {
            Some(Value::Str(s)) => Some(s.as_bytes()),
            _ => None,
        };
        let Some(value) = field(0) else { continue };
        if field(1).is_some_and(|p| !path.starts_with(c_cut(p)))
            || field(2).is_some_and(|d| !in_domain(name, d))
            || (!use_ssl && data.get(&ArrayKey::Int(3)).is_some())
        {
            continue;
        }
        if !first {
            headers.extend_from_slice(b"; ");
        }
        first = false;
        append_header_value(host, headers, key.as_bytes(), "Cookie")?;
        headers.push(b'=');
        append_header_value(host, headers, value, "Cookie")?;
    }
    headers.extend_from_slice(b"\r\n");
    Ok(())
}

/// One `Set-Cookie:` value.
fn set_cookie(cookies: &mut PhpArray, cookie: &[u8], uri: &PhpUri) {
    let cookie = c_cut(cookie);
    let Some(eq) = cookie.iter().position(|&b| b == b'=') else {
        return;
    };
    let semi = cookie.iter().position(|&b| b == b';');
    if semi.is_some_and(|s| s <= eq) {
        return;
    }
    let mut z = PhpArray::new();
    let value = &cookie[eq + 1..semi.unwrap_or(cookie.len())];
    z.insert(ArrayKey::Int(0), Value::str(value));
    if let Some(semi) = semi {
        let mut rest = &cookie[semi + 1..];
        while !rest.is_empty() {
            let skip = rest.iter().take_while(|&&b| b == b' ').count();
            rest = &rest[skip..];
            let end = rest.iter().position(|&b| b == b';');
            let option = &rest[..end.unwrap_or(rest.len())];
            if let Some(v) = option.strip_prefix(b"path=") {
                z.insert(ArrayKey::Int(1), Value::str(v));
            } else if let Some(v) = option.strip_prefix(b"domain=") {
                z.insert(ArrayKey::Int(2), Value::str(v));
            } else if option.starts_with(b"secure") {
                z.insert(ArrayKey::Int(3), Value::Bool(true));
            }
            match end {
                Some(e) => rest = &rest[e + 1..],
                None => break,
            }
        }
    }
    if z.get(&ArrayKey::Int(1)).is_none() {
        let t = uri.path.as_deref().unwrap_or(b"/");
        if let Some(c) = t.iter().rposition(|&b| b == b'/') {
            z.insert(ArrayKey::Int(1), Value::str(&t[..c]));
        }
    }
    if z.get(&ArrayKey::Int(2)).is_none() {
        let v = uri.host.clone().unwrap_or_default();
        z.insert(ArrayKey::Int(2), Value::str(v));
    }
    let name = rhp_values::PhpStr::from(&cookie[..eq]);
    cookies.insert(ArrayKey::from_php_str(&name), Value::Array(z));
}

/// `SoapClient::__doRequest()`: the response, `None` when there is none
/// (a fault is set then, as for `one_way` it is not needed).
#[allow(clippy::too_many_arguments)]
pub(super) fn make_http_soap_request(
    host: &mut dyn Host,
    this: &ObjectHandle,
    buf: &Value,
    location: &[u8],
    action: &[u8],
    version: i64,
    uri_parser_class: Option<&[u8]>,
    one_way: bool,
) -> R<Option<Value>> {
    let action = c_cut(action);
    let mut request = conv::to_str(buf);
    let mut headers_z = Vec::new();
    // Compress request
    if let Value::Int(c) = client_prop(this, "compression") {
        let level = (c & 0x0f).min(9);
        if c & SOAP_COMPRESSION_ACCEPT != 0 {
            headers_z.extend_from_slice(b"Accept-Encoding: gzip, deflate\r\n");
        }
        if level > 0 {
            let (func, args, name) = if c & SOAP_COMPRESSION_DEFLATE != 0 {
                (
                    "gzcompress",
                    vec![buf.clone(), Value::Int(level)],
                    "deflate",
                )
            } else {
                let args = vec![buf.clone(), Value::Int(level), Value::Int(0x1f)];
                ("gzencode", args, "gzip")
            };
            headers_z.extend_from_slice(format!("Content-Encoding: {name}\r\n").as_bytes());
            match host.call_callable(&Value::str(func), &args)? {
                Value::Str(s) => request = s,
                _ => return Ok(None),
            }
        }
    }

    let mut use_proxy = false;
    let mut stream = match client_prop(this, "httpsocket") {
        s @ Value::Resource(_) => {
            if let Value::Int(n) = client_prop(this, "_use_proxy") {
                use_proxy = n != 0;
            }
            Some(s)
        }
        _ => None,
    };
    let mut uri = None;
    if !c_cut(location).is_empty() {
        uri = uri::parse_to_struct(host, uri_parser(uri_parser_class)?, location);
    }
    let context = match client_prop(this, "_stream_context") {
        c @ Value::Resource(_) => Some(c),
        _ => None,
    };
    let context = context.as_ref();
    let http_opt =
        |host: &dyn Host, name: &str| context_option(host, context?, b"http", name.as_bytes());
    let mut redirect_max = match http_opt(host, "max_redirects") {
        Some(Value::Int(n)) => n,
        Some(Value::Str(s)) => match conv::numeric_string(s.as_bytes()) {
            Some(conv::Num::Int(n)) => n,
            _ => 20,
        },
        _ => 20,
    };
    let mut http_msg: Option<Vec<u8>> = None;

    loop {
        // try_again:
        let Some(mut url) = uri.take().filter(|u| u.host.is_some()) else {
            return fault(host, this, "Unable to parse URL");
        };
        let use_ssl = match url.scheme.as_deref() {
            Some(b"https") => true,
            Some(b"http") => false,
            _ => {
                let msg = "Unknown protocol. Only http and https are allowed.";
                return fault(host, this, msg);
            }
        };
        if url.port == 0 {
            url.port = if use_ssl { 443 } else { 80 };
        }

        if let Some(s) = &stream {
            // Check if request to the same host
            let orig = object_handlers::payload::<UrlObject>(&client_prop(this, "httpurl"));
            let same = orig.is_some_and(|o| {
                let o = &o.0;
                let https = o.scheme.as_deref() == Some(b"https");
                (use_proxy && !use_ssl)
                    || (https == use_ssl && o.host == url.host && o.port == url.port)
            });
            // Check if keep-alive connection is still opened
            if !same || host.stream_eof(s) {
                close(host, this, s, true);
                stream = None;
                use_proxy = false;
            }
        }
        let s = match &stream {
            Some(s) => s.clone(),
            None => match http_connect(host, this, &url, use_ssl, context, &mut use_proxy)? {
                Some(s) => {
                    set_client_prop(host, this, "httpsocket", s.clone());
                    let n = Value::Int(use_proxy as i64);
                    set_client_prop(host, this, "_use_proxy", n);
                    s
                }
                None => return fault(host, this, "Could not connect to host"),
            },
        };
        let trace = matches!(client_prop(this, "trace"), Value::Bool(true));
        let url = remember_url(host, this, url);
        let url = &url.0;

        let mut out = b"POST ".to_vec();
        if use_proxy && !use_ssl {
            out.extend_from_slice(url.scheme.as_deref().unwrap_or(b""));
            out.extend_from_slice(b"://");
            out.extend_from_slice(url.host.as_deref().unwrap_or(b""));
            out.extend_from_slice(format!(":{}", url.port).as_bytes());
        }
        out.extend_from_slice(&path_and_query(url));
        if let Some(f) = &url.fragment {
            out.push(b'#');
            out.extend_from_slice(f);
        }
        let http_1_1 =
            !matches!(http_opt(host, "protocol_version"), Some(Value::Float(v)) if v == 1.0);
        out.extend_from_slice(if http_1_1 {
            b" HTTP/1.1\r\n"
        } else {
            b" HTTP/1.0\r\n"
        });
        out.extend_from_slice(b"Host: ");
        out.extend_from_slice(&host_port(url, if use_ssl { 443 } else { 80 }));
        let keep_alive = !matches!(client_prop(this, "_keep_alive"), Value::Bool(false));
        out.extend_from_slice(if http_1_1 && keep_alive {
            &b"\r\nConnection: Keep-Alive\r\n"[..]
        } else {
            b"\r\nConnection: close\r\n"
        });
        let ua = match (
            client_prop(this, "_user_agent"),
            http_opt(host, "user_agent"),
        ) {
            (Value::Str(s), _) | (_, Some(Value::Str(s))) => Some(s.as_bytes().to_vec()),
            _ => crate::main::ini::ini_value(b"user_agent").flatten(),
        };
        match ua {
            Some(ua) if ua.is_empty() => {}
            Some(ua) => {
                out.extend_from_slice(b"User-Agent: ");
                append_header_value(host, &mut out, &ua, "User-Agent")?;
                out.extend_from_slice(b"\r\n");
            }
            None => {
                let v = crate::version::PHP_VERSION;
                out.extend_from_slice(format!("User-Agent: PHP-SOAP/{v}\r\n").as_bytes());
            }
        }
        out.extend_from_slice(&headers_z);

        let soap_1_2 = version == SOAP_1_2 as i64;
        out.extend_from_slice(b"Content-Type: ");
        match http_opt(host, "content_type") {
            Some(Value::Str(t)) if !t.as_bytes().is_empty() => {
                append_header_value(host, &mut out, t.as_bytes(), "Content-Type")?;
            }
            _ if soap_1_2 => out.extend_from_slice(b"application/soap+xml; charset=utf-8"),
            _ => out.extend_from_slice(b"text/xml; charset=utf-8"),
        }
        out.extend_from_slice(if soap_1_2 {
            b"; action=\""
        } else {
            b"\r\nSOAPAction: \""
        });
        append_header_value(host, &mut out, action, "SOAPAction")?;
        out.extend_from_slice(b"\"\r\nContent-Length: ");
        out.extend_from_slice(request.as_bytes().len().to_string().as_bytes());
        out.extend_from_slice(b"\r\n");

        // HTTP Authentication
        let mut has_authorization = false;
        if let Value::Str(login) = client_prop(this, "_login") {
            has_authorization = true;
            let login = login.as_bytes();
            if let Value::Array(digest) = client_prop(this, "_digest") {
                match digest_header(host, this, url, login, digest) {
                    Ok(h) => out.extend_from_slice(&h),
                    Err(t) => {
                        close(host, this, &s, true);
                        return Err(t);
                    }
                }
            } else {
                let password = client_prop(this, "_password");
                basic(&mut out, "Authorization", login, &password);
            }
        }
        // Proxy HTTP Authentication
        let has_proxy_authorization = use_proxy && !use_ssl && proxy_authentication(this, &mut out);
        // Send cookies along with request
        let mut has_cookies = false;
        if let Value::Array(cookies) = client_prop(this, "_cookies") {
            if cookies.len() != 0 && !cookies.is_packed() {
                has_cookies = true;
                cookies_header(host, &cookies, url, use_ssl, &mut out)?;
            }
        }
        http_context_headers(
            host,
            context,
            has_authorization,
            has_proxy_authorization,
            has_cookies,
            &mut out,
        );
        out.extend_from_slice(b"\r\n");
        if trace {
            let v = Value::str(out.clone());
            set_client_prop(host, this, "__last_request_headers", v);
        }
        out.extend_from_slice(request.as_bytes());
        if host.stream_write(&s, &out) != Some(out.len()) {
            close(host, this, &s, true);
            return fault(host, this, "Failed Sending HTTP SOAP request");
        }
        drop(out);

        let mut headers = Vec::new();
        let mut http_1_1 = false;
        let mut status = 0;
        if !one_way || trace {
            loop {
                match read_headers(|| host.stream_gets_max(&s, HEADER_LINE - 1)) {
                    Some(h) => headers = h,
                    None => {
                        close(host, this, &s, false);
                        return fault(host, this, "Error Fetching http headers");
                    }
                }
                if trace {
                    let v = Value::str(headers.clone());
                    set_client_prop(host, this, "__last_response_headers", v);
                }
                // Check to see what HTTP status was sent
                http_1_1 = false;
                status = 0;
                if let Some(v) = header(&headers, "HTTP/") {
                    http_1_1 = v.starts_with(b"1.1");
                    if let Some(p) = v.iter().position(|&b| b == b' ') {
                        let rest = &v[p + 1..];
                        status = crate::c_atol(rest) as i32;
                        if let Some(p) = rest.iter().position(|&b| b == b' ') {
                            http_msg = Some(rest[p + 1..].to_vec());
                        }
                    }
                }
                // Try and get headers again
                if status != 100 {
                    break;
                }
            }
        }
        if one_way {
            // the headers were only fetched because of the trace option
            close(host, this, &s, false);
            return Ok(Some(Value::str("")));
        }

        // Grab and send back every cookie
        let mut rest = &headers[..];
        while let Some((cookie, after)) = header_at(rest, "Set-Cookie:") {
            if let Value::Array(mut cookies) = client_prop(this, "_cookies") {
                set_cookie(&mut cookies, cookie, url);
                set_client_prop(host, this, "_cookies", Value::Array(cookies));
            }
            rest = after;
        }

        // See if the server requested a close
        let says = |word: &[u8]| {
            let is = |name| {
                header(&headers, name).is_some_and(|v| v.len() >= word.len() && has_prefix(v, word))
            };
            (use_proxy && !use_ssl && is("Proxy-Connection:")) || is("Connection:")
        };
        let http_close = if http_1_1 {
            says(b"close")
        } else {
            !says(b"Keep-Alive")
        };
        let Some(body) = get_http_body(host, &s, http_close, &headers) else {
            close(host, this, &s, false);
            let msg =
                "Error Fetching http body, No Content-Length, connection closed or chunked data";
            return fault(host, this, msg);
        };
        stream = if http_close {
            close(host, this, &s, false);
            None
        } else {
            Some(s)
        };

        // Process HTTP status codes
        if (300..400).contains(&status) {
            if let Some(loc) = header(&headers, "Location:") {
                let parser = uri_parser(uri_parser_class)?;
                if let Some(mut new) = uri::parse_to_struct(host, parser, c_cut(loc)) {
                    relative(&mut new, url);
                    uri = Some(new);
                    redirect_max -= 1;
                    if redirect_max < 1 {
                        return fault(host, this, "Redirection limit reached, aborting");
                    }
                    continue;
                }
            }
        } else if status == 401 {
            // Digest authentication
            let auth = header(&headers, "WWW-Authenticate:").unwrap_or(b"");
            if auth.starts_with(b"Digest")
                && !matches!(client_prop(this, "_digest"), Value::Array(_))
                && matches!(client_prop(this, "_login"), Value::Str(_))
                && matches!(client_prop(this, "_password"), Value::Str(_))
            {
                if let Some(digest) = parse_digest(c_cut(auth)) {
                    set_client_prop(host, this, "_digest", Value::Array(digest));
                    uri = Some(copy(url));
                    continue;
                }
            }
        }

        return response(host, this, &headers, body, status, http_msg);
    }
}

/// The `Soap\Url` of the connection.
fn remember_url(host: &mut dyn Host, this: &ObjectHandle, url: PhpUri) -> Rc<UrlObject> {
    let state = Rc::new(UrlObject(url));
    if let Some(v @ Value::Object(_)) = host.instantiate(b"Soap\\Url", vec![]) {
        if let Value::Object(h) = &v {
            object_handlers::set_payload(h, state.clone());
        }
        set_client_prop(host, this, "httpurl", v);
    }
    state
}

fn copy(u: &PhpUri) -> PhpUri {
    PhpUri {
        scheme: u.scheme.clone(),
        user: u.user.clone(),
        password: u.password.clone(),
        host: u.host.clone(),
        port: u.port,
        path: u.path.clone(),
        query: u.query.clone(),
        fragment: u.fragment.clone(),
    }
}

/// A `Location:` without a scheme, seen from `old`.
fn relative(new: &mut PhpUri, old: &PhpUri) {
    let (None, Some(path)) = (&new.scheme, new.path.clone()) else {
        return;
    };
    new.scheme = old.scheme.clone();
    if new.host.is_none() {
        new.host = old.host.clone();
        new.port = old.port;
    }
    if path.first() == Some(&b'/') {
        return;
    }
    let base: &[u8] = match &old.path {
        Some(t) => match t.iter().rposition(|&b| b == b'/') {
            Some(p) => &t[..=p],
            None => return,
        },
        None => b"/",
    };
    new.path = Some([base, &path[..]].concat());
}

/// What a final response has to say.
fn response(
    host: &mut dyn Host,
    this: &ObjectHandle,
    headers: &[u8],
    body: Vec<u8>,
    status: i32,
    http_msg: Option<Vec<u8>>,
) -> R<Option<Value>> {
    // Check and see if the server even sent a xml document
    let content_type_xml = header(headers, "Content-Type:").is_some_and(|t| {
        let t = t.split(|&b| b == b';').next().unwrap_or(t);
        // (as long as the header is)
        b"text/xml".starts_with(t) || b"application/soap+xml".starts_with(t)
    });
    // Decompress response
    let mut body = Value::str(body);
    if let Some(encoding) = header(headers, "Content-Encoding:") {
        let func = match encoding {
            b"gzip" | b"x-gzip" => "gzdecode",
            b"deflate" => "gzuncompress",
            _ => return fault(host, this, "Unknown Content-Encoding"),
        };
        body = host.call_callable(&Value::str(func), &[body])?;
        if !matches!(body, Value::Str(_)) {
            return fault(host, this, "Can't uncompress compressed response");
        }
    }
    if status >= 400 {
        let s = conv::to_str(&body);
        let s = s.as_bytes();
        let blank = s
            .iter()
            .take_while(|&&b| b != 0 && (b as i8) < b' ' as i8)
            .count();
        if s.is_empty() || (!content_type_xml && !s[blank..].starts_with(b"<?xml")) {
            add_soap_fault(host, this, Some("HTTP"), http_msg.as_deref())?;
            return Ok(None);
        }
    }
    Ok(Some(body))
}

fn has_prefix(s: &[u8], prefix: &[u8]) -> bool {
    s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// get_http_header_value_nodup: the value of the first header `name`, and
/// what follows it.
fn header_at<'a>(headers: &'a [u8], name: &str) -> Option<(&'a [u8], &'a [u8])> {
    let mut pos = headers;
    loop {
        if has_prefix(pos, name.as_bytes()) {
            let rest = &pos[name.len()..];
            let blank = rest
                .iter()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count();
            let rest = &rest[blank..];
            let end = match rest.iter().position(|&b| b == b'\n') {
                None => rest.len(),
                Some(0) => 0,
                Some(mut e) => {
                    if rest[e - 1] == b'\r' {
                        e -= 1;
                    }
                    while e > 0 && matches!(rest[e - 1], b' ' | b'\t') {
                        e -= 1;
                    }
                    e
                }
            };
            return Some((&rest[..end], &rest[end..]));
        }
        let nl = pos.iter().position(|&b| b == b'\n')?;
        pos = &pos[nl + 1..];
    }
}

fn header<'a>(headers: &'a [u8], name: &str) -> Option<&'a [u8]> {
    header_at(headers, name).map(|(v, _)| v)
}

/// `sscanf(line, "%x", &n)`
fn scan_hex(line: &[u8]) -> Option<u32> {
    let blank = line.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let mut s = &line[blank..];
    let neg = s.first() == Some(&b'-');
    if matches!(s.first(), Some(b'-' | b'+')) {
        s = &s[1..];
    }
    if has_prefix(s, b"0x") && s.get(2).is_some_and(u8::is_ascii_hexdigit) {
        s = &s[2..];
    }
    let digits = s.iter().take_while(|b| b.is_ascii_hexdigit()).count();
    if digits == 0 {
        return None;
    }
    let n = s[..digits].iter().fold(0u64, |a, &d| {
        a.saturating_mul(16)
            .saturating_add((d as char).to_digit(16).unwrap_or(0) as u64)
    }) as u32;
    Some(if neg { n.wrapping_neg() } else { n })
}

/// Read up to `n` bytes more into `out`; whether they all came.
fn read_exact(host: &mut dyn Host, s: &Value, out: &mut Vec<u8>, n: usize) -> bool {
    let mut left = n;
    while left > 0 {
        match host.stream_read(s, left.min(1 << 20) as i64) {
            Some(b) if !b.is_empty() => {
                out.extend_from_slice(&b);
                left = left.saturating_sub(b.len());
            }
            _ => return false,
        }
    }
    true
}

fn getc(host: &mut dyn Host, s: &Value) -> Option<u8> {
    host.stream_read(s, 1)?.first().copied()
}

fn get_http_body(host: &mut dyn Host, s: &Value, close: bool, headers: &[u8]) -> Option<Vec<u8>> {
    let is = |name: &str, word: &[u8]| header(headers, name).is_some_and(|v| has_prefix(v, word));
    let header_close = close || is("Connection:", b"close");
    let chunked = is("Transfer-Encoding:", b"chunked");
    let mut length = 0i32;
    if let Some(v) = header(headers, "Content-Length:") {
        length = crate::c_atol(v) as i32;
        if length == 0 && !chunked {
            // Empty response
            return Some(Vec::new());
        }
    }

    let mut body = Vec::new();
    if chunked {
        let mut done = false;
        let mut line = Vec::new();
        while !done {
            // (at the end the last line is looked at again)
            if let Some(l) = host.stream_gets_max(s, HEADER_LINE - 1) {
                line = l;
            }
            let size = scan_hex(c_cut(&line))? as usize;
            if size == 0 {
                break;
            }
            if !mem::reserve_str(body.len() + size) {
                return None;
            }
            done = !read_exact(host, s, &mut body, size);
            // Eat up '\r' '\n'
            let mut ch = getc(host, s);
            if ch == Some(b'\r') {
                ch = getc(host, s);
            }
            if ch != Some(b'\n') {
                // Something wrong in chunked encoding
                return None;
            }
        }
        // Ignore trailer headers
        while let Some(l) = host.stream_gets_max(s, HEADER_LINE - 1) {
            if l.starts_with(b"\r\n") || l.starts_with(b"\n") {
                // empty line marks end of headers
                break;
            }
        }
    } else if length != 0 {
        let length = usize::try_from(length).ok()?;
        if !mem::reserve_str(length) {
            return None;
        }
        read_exact(host, s, &mut body, length);
    } else if header_close {
        loop {
            if !mem::grow_buffer(&mut body, 4096) {
                return None;
            }
            if let Some(b) = host.stream_read(s, 4096) {
                body.extend_from_slice(&b);
            }
            if host.stream_eof(s) {
                break;
            }
        }
    } else {
        return None;
    }
    Some(body)
}

/// get_http_headers: lines up to an empty one.
fn read_headers(mut gets: impl FnMut() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(line) = gets() {
        if line.starts_with(b"\r\n") || line.starts_with(b"\n") {
            return Some(out);
        }
        if !mem::grow_buffer(&mut out, line.len()) {
            return None;
        }
        out.extend_from_slice(c_cut(&line));
    }
    None
}
