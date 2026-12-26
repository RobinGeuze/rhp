//! soap.c's `SoapClient`.

use rhp_values::{ArrayKey, ObjectHandle, PhpArray, Value};

use super::encoding::{c_cut, encode_finish, encode_reset_ns, take_raised, R};
use super::http::make_http_soap_request;
use super::packet_soap::parse_packet_soap;
use super::serialize::{
    dump, function_to_string, get_function, serialize_function_call, type_to_string,
};
use super::types::*;
use super::xml::{z, Doc};
use super::*;
use crate::ext::libxml::sys::{xmlCharEncCloseFunc, xmlFindCharEncodingHandler};
use crate::zend::zpp::try_assign_ref;
use crate::{Host, Thrown};

/// `soap_client_object`
struct Client {
    typemap: Option<Typemap>,
}

/// `args` are the arguments after `$this`.
pub(super) fn call(
    host: &mut dyn Host,
    method: &str,
    this: &ObjectHandle,
    args: &[Value],
) -> R<Value> {
    match method {
        "__construct" => construct(host, this, args),
        "__call" => {
            let Value::Array(a) = &args[1] else {
                return Ok(Value::Null);
            };
            call_common(host, this, &args[0], a, None, None, None, None, None)
        }
        "__soapCall" => soap_call(host, this, args),
        "__getFunctions" => Ok(this_sdl(this).map_or(Value::Null, |sdl| {
            let functions = sdl.functions.borrow();
            list(functions.values().map(|f| function_to_string(f)))
        })),
        "__getTypes" => Ok(this_sdl(this).map_or(Value::Null, |sdl| {
            let types = sdl.types.borrow();
            list(types.values().map(|t| {
                let mut buf = Vec::new();
                type_to_string(t, &mut buf, 0);
                buf
            }))
        })),
        "__getLastRequest" => Ok(client_prop(this, "__last_request")),
        "__getLastResponse" => Ok(client_prop(this, "__last_response")),
        "__getLastRequestHeaders" => Ok(client_prop(this, "__last_request_headers")),
        "__getLastResponseHeaders" => Ok(client_prop(this, "__last_response_headers")),
        "__doRequest" => do_request_method(host, this, args),
        "__setCookie" => {
            if let (Value::Array(mut cookies), Value::Str(name)) =
                (client_prop(this, "_cookies"), &args[0])
            {
                let key = ArrayKey::from_php_str(name);
                if matches!(args[1], Value::Null) {
                    cookies.remove(&key);
                } else {
                    let mut c = PhpArray::new();
                    c.insert(ArrayKey::Int(0), args[1].clone());
                    cookies.insert(key, Value::Array(c));
                }
                set_client_prop(host, this, "_cookies", Value::Array(cookies));
            }
            Ok(Value::Null)
        }
        "__getCookies" => Ok(client_prop(this, "_cookies")),
        "__setSoapHeaders" => {
            let headers = match soap_headers(host, &args[0], 1, "__setSoapHeaders", "headers")? {
                Some(a) => Value::Array(a),
                None => Value::Null,
            };
            set_client_prop(host, this, "__default_headers", headers);
            Ok(Value::Bool(true))
        }
        "__setLocation" => {
            let old = client_prop(this, "location");
            let new = if is_empty(&args[0]) {
                Value::Null
            } else {
                args[0].clone()
            };
            set_client_prop(host, this, "location", new);
            Ok(old)
        }
        _ => Ok(Value::Null),
    }
}

fn list(items: impl Iterator<Item = Vec<u8>>) -> Value {
    let mut out = PhpArray::new();
    for s in items {
        out.push(Value::str(s));
    }
    Value::Array(out)
}

/// FETCH_THIS_SDL
fn this_sdl(this: &ObjectHandle) -> Option<SdlPtr> {
    object_handlers::payload::<SdlObject>(&client_prop(this, "sdl")).map(|s| s.0.clone())
}

fn construct(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    let options = match args.get(1) {
        Some(Value::Array(a)) => Some(a),
        _ => None,
    };
    match opt(options, "classmap") {
        None => {}
        Some(Value::Array(a)) if only_string_keys(&a) => {}
        Some(Value::Array(_)) => {
            return Err(Thrown::error(
                "ValueError",
                "SoapClient::__construct(): Argument #2 ($options) \"classmap\" option must be an associative array",
            ))
        }
        Some(v) => return Err(option_type(host, "SoapClient", "classmap", "array", &v)),
    }
    let wsdl = match &args[0] {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        _ => None,
    };
    let code = Code::begin(this, "Client");
    let r = construct_code(host, this, wsdl.as_deref(), options);
    code.end_client(r).map(|()| Value::Null)
}

/// `"name" option must be of type ...`
pub(super) fn option_type(
    host: &mut dyn Host,
    class: &str,
    name: &str,
    wanted: &str,
    v: &Value,
) -> Thrown {
    let given = crate::zend::zpp::zval_type_name(host, v);
    Thrown::type_error(format!(
        "{class}::__construct(): Argument #2 ($options) \"{name}\" option must be of type {wanted}, {given} given"
    ))
}

fn construct_code(
    host: &mut dyn Host,
    this: &ObjectHandle,
    wsdl: Option<&[u8]>,
    options: Option<&PhpArray>,
) -> R<()> {
    let mut version = SOAP_1_1;
    let mut cache_wsdl = cache_mode(host);
    let mut typemap_ht = None;
    if options.is_some() {
        let get = |name: &str| opt(options, name);
        let string = |name: &str| get(name).filter(|v| matches!(v, Value::Str(_)));
        let int = |name: &str| match get(name) {
            Some(Value::Int(n)) => Some(n),
            _ => None,
        };
        if wsdl.is_none() {
            // Fetching non-WSDL mode options
            match string("uri") {
                Some(v) => set_client_prop(host, this, "uri", v),
                None => {
                    let msg = b"'uri' option is required in nonWSDL mode";
                    return Err(docref_error(host, msg));
                }
            }
            for name in ["style", "use"] {
                if let Some(n @ 1..=2) = int(name) {
                    set_client_prop(host, this, name, Value::Int(n));
                }
            }
        }
        match string("location") {
            Some(v) => set_client_prop(host, this, "location", v),
            None if wsdl.is_none() => {
                let msg = b"'location' option is required in nonWSDL mode";
                return Err(docref_error(host, msg));
            }
            None => {}
        }
        if let Some(n @ 1..=2) = int("soap_version") {
            version = n as i32;
        }
        if let Some(v) = string("login") {
            set_client_prop(host, this, "_login", v);
            if let Some(v) = string("password") {
                set_client_prop(host, this, "_password", v);
            }
            if int("authentication") == Some(SOAP_AUTHENTICATION_DIGEST) {
                set_client_prop(host, this, "_use_digest", Value::Bool(true));
            }
        }
        if let Some(v) = string("proxy_host") {
            set_client_prop(host, this, "_proxy_host", v);
            if let Some(v) = get("proxy_port") {
                let n = crate::zend::zpp::zval_get_long(host, &v)?;
                set_client_prop(host, this, "_proxy_port", Value::Int(n));
            }
            if let Some(v) = string("proxy_login") {
                set_client_prop(host, this, "_proxy_login", v);
                if let Some(v) = string("proxy_password") {
                    set_client_prop(host, this, "_proxy_password", v);
                }
            }
        }
        if matches!(get("trace"), Some(Value::Bool(true) | Value::Int(1))) {
            set_client_prop(host, this, "trace", Value::Bool(true));
        }
        let off = |name: &str| matches!(get(name), Some(Value::Bool(false) | Value::Int(0)));
        if off("exceptions") {
            set_client_prop(host, this, "_exceptions", Value::Bool(false));
        }
        if let Some(n) = int("compression") {
            let functions = ["gzinflate", "gzdeflate", "gzuncompress", "gzcompress"];
            if functions.iter().all(|f| host.function_exists(f.as_bytes()))
                && host.function_exists(b"gzencode")
            {
                set_client_prop(host, this, "compression", Value::Int(n));
            }
        }
        if let Some(Value::Str(s)) = get("encoding") {
            let name = z(s.as_bytes());
            let handler = unsafe { xmlFindCharEncodingHandler(name.as_ptr()) };
            if handler.is_null() {
                let msg = [b"Invalid 'encoding' option - '", c_cut(s.as_bytes()), b"'"].concat();
                return Err(docref_error(host, &msg));
            }
            unsafe { xmlCharEncCloseFunc(handler) };
            set_client_prop(host, this, "_encoding", Value::Str(s));
        }
        if let Some(v @ Value::Array(_)) = get("classmap") {
            set_client_prop(host, this, "_classmap", v);
        }
        let context = match get("stream_context") {
            Some(v @ Value::Resource(_)) => host.resolve_stream_context(&v),
            _ => None,
        };
        let context =
            context.unwrap_or_else(|| host.create_stream_context(Value::Array(PhpArray::new())));
        if let Some(v) = string("local_cert") {
            host.stream_context_set_option(&context, b"ssl", b"local_cert", v);
            if let Some(v) = string("passphrase") {
                host.stream_context_set_option(&context, b"ssl", b"passphrase", v);
            }
        }
        if let Some(Value::Array(a)) = get("typemap") {
            typemap_ht = Some(a).filter(|a| !a.is_empty());
        }
        if let Some(n) = int("features") {
            set_client_prop(host, this, "_features", Value::Int(n));
        }
        if let Some(v) = get("connection_timeout") {
            let n = crate::zend::zpp::zval_get_long(host, &v)?;
            if n > 0 {
                set_client_prop(host, this, "_connection_timeout", Value::Int(n));
            }
        }
        set_client_prop(host, this, "_stream_context", context);
        if let Some(n) = int("cache_wsdl") {
            cache_wsdl = n;
        }
        if let Some(v) = string("user_agent") {
            set_client_prop(host, this, "_user_agent", v);
        }
        if off("keep_alive") {
            set_client_prop(host, this, "_keep_alive", Value::Bool(false));
        }
        if let Some(n) = int("ssl_method") {
            set_client_prop(host, this, "_ssl_method", Value::Int(n));
            docref(
                host,
                8192,
                b"The \"ssl_method\" option is deprecated. Use \"ssl\" stream context options instead",
            )?;
        }
        if let Some(Value::Array(a)) = get("keep_headers") {
            let mut keep = 0;
            for v in a.values() {
                let Value::Str(s) = crate::deref(v) else {
                    continue;
                };
                keep |= match &s.as_bytes().to_ascii_lowercase()[..] {
                    b"authorization" => WSDL_HEADER_KEEP_AUTHORIZATION,
                    b"proxy-authorization" => WSDL_HEADER_KEEP_PROXY_AUTHORIZATION,
                    b"cookie" => WSDL_HEADER_KEEP_COOKIES,
                    _ => 0,
                };
            }
            set_client_prop(host, this, "_keep_headers", Value::Int(keep));
        }
    } else if wsdl.is_none() {
        let msg = b"'location' and 'uri' options are required in nonWSDL mode";
        return Err(docref_error(host, msg));
    }

    set_client_prop(host, this, "_soap_version", Value::Int(version as i64));
    let mut sdl = None;
    if let Some(wsdl) = wsdl {
        let old = with(|g| g.soap_version.replace(version));
        let loaded = sdl::get_sdl(host, this, wsdl, cache_wsdl)?;
        if let Some(v @ Value::Object(_)) = host.instantiate(b"Soap\\Sdl", vec![]) {
            if let Value::Object(h) = &v {
                object_handlers::set_payload(h, Rc::new(SdlObject(loaded.clone())));
            }
            set_client_prop(host, this, "sdl", v);
        }
        with(|g| g.soap_version.set(old));
        sdl = Some(loaded);
    }
    if let Some(ht) = typemap_ht {
        let typemap = create_typemap(host, sdl.as_deref(), &ht)?;
        object_handlers::set_payload(this, Rc::new(Client { typemap }));
    }
    Ok(())
}

/// The `SoapHeader|array|null` argument number `n`, as an array.
fn soap_headers(
    host: &mut dyn Host,
    v: &Value,
    n: usize,
    method: &str,
    arg: &str,
) -> R<Option<PhpArray>> {
    match v {
        Value::Null => Ok(None),
        Value::Array(a) => {
            if a.values()
                .any(|v| !is_a_value(host, &crate::deref(v), "SoapHeader"))
            {
                return Err(docref_error(host, b"Invalid SOAP header"));
            }
            Ok(Some(a.clone()))
        }
        v if is_a_value(host, v, "SoapHeader") => {
            let mut a = PhpArray::new();
            a.push(v.clone());
            Ok(Some(a))
        }
        v => {
            let given = crate::zend::zpp::zval_value_name(host, v);
            Err(Thrown::type_error(format!(
                "SoapClient::{method}(): Argument #{n} (${arg}) must be of type SoapHeader|array|null, {given} given"
            )))
        }
    }
}

fn soap_call(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    let options = match &args[2] {
        Value::Array(a) => Some(a),
        _ => None,
    };
    let text = |name: &str| match opt(options, name) {
        Some(Value::Str(s)) => Some(s.as_bytes().to_vec()),
        _ => None,
    };
    let (location, action, uri) = (text("location"), text("soapaction"), text("uri"));
    let output: Option<Vec<Value>> = match &args[4] {
        Value::Array(a) => Some(a.values().cloned().collect()),
        _ => None,
    };
    if let Some(r) = &output {
        try_assign_ref(host, r, 0, Value::Array(PhpArray::new()))?;
    }
    let headers = soap_headers(host, &args[3], 4, "__soapCall", "inputHeaders")?;
    let Value::Array(a) = &args[1] else {
        return Ok(Value::Null);
    };
    let mut out = PhpArray::new();
    let r = call_common(
        host,
        this,
        &args[0],
        a,
        location,
        action,
        uri,
        headers,
        output.is_some().then_some(&mut out),
    );
    if let (Some(r), true) = (&output, !out.is_empty()) {
        try_assign_ref(host, r, 0, Value::Array(out))?;
    }
    r
}

/// soap_client_call_common
#[allow(clippy::too_many_arguments)]
fn call_common(
    host: &mut dyn Host,
    this: &ObjectHandle,
    function: &Value,
    args: &PhpArray,
    location: Option<Vec<u8>>,
    action: Option<Vec<u8>>,
    uri: Option<Vec<u8>>,
    mut headers: Option<PhpArray>,
    output_headers: Option<&mut PhpArray>,
) -> R<Value> {
    // Add default headers
    if let Value::Array(default) = client_prop(this, "__default_headers") {
        match &mut headers {
            Some(h) => {
                for v in default.values() {
                    if matches!(v, Value::Object(_)) {
                        h.push(v.clone());
                    }
                }
            }
            None => headers = Some(default),
        }
    }
    let args: Vec<Value> = args.values().map(crate::deref).collect();
    let function = rhp_values::conv::to_str(function);

    let code = Code::begin(this, "Client");
    if matches!(client_prop(this, "trace"), Value::Bool(true)) {
        set_client_prop(host, this, "__last_request", Value::Null);
        set_client_prop(host, this, "__last_response", Value::Null);
    }
    let version = match client_prop(this, "_soap_version") {
        Value::Int(2) => SOAP_1_2,
        _ => SOAP_1_1,
    };
    let location = location.or_else(|| match client_prop(this, "location") {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        _ => None,
    });
    set_client_prop(host, this, "__soap_fault", Value::Null);
    with(|g| g.soap_version.set(version));
    let encoding = match client_prop(this, "_encoding") {
        Value::Str(s) => unsafe { xmlFindCharEncodingHandler(z(s.as_bytes()).as_ptr()) },
        _ => std::ptr::null_mut(),
    };
    let sdl = this_sdl(this);
    let old = Settings {
        sdl: sdl.clone(),
        encoding,
        class_map: match client_prop(this, "_classmap") {
            Value::Array(a) => Some(a),
            _ => None,
        },
        typemap: object_handlers::payload_of::<Client>(this).and_then(|c| c.typemap.clone()),
        features: match client_prop(this, "_features") {
            Value::Int(n) => n,
            _ => 0,
        },
    }
    .set();
    let call = Outgoing {
        this,
        version,
        name: function.as_bytes(),
        args: &args,
        headers: headers.as_ref(),
    };
    let r = do_soap_call(
        host,
        &call,
        sdl.as_ref(),
        location.as_deref(),
        action.as_deref(),
        uri.as_deref(),
        output_headers,
    );
    if !encoding.is_null() {
        unsafe { xmlCharEncCloseFunc(encoding) };
    }
    drop(old.set());
    encode_finish();
    code.end_client(r)
}

struct Outgoing<'a> {
    this: &'a ObjectHandle,
    version: i32,
    name: &'a [u8],
    args: &'a [Value],
    headers: Option<&'a PhpArray>,
}

fn do_soap_call(
    host: &mut dyn Host,
    call: &Outgoing,
    sdl: Option<&SdlPtr>,
    location: Option<&[u8]>,
    action: Option<&[u8]>,
    call_uri: Option<&[u8]>,
    mut output_headers: Option<&mut PhpArray>,
) -> R<Value> {
    let this = call.this;
    let mut ret = Value::Null;
    let mut ok = false;
    let client = |host: &mut dyn Host, msg: &[u8]| {
        add_soap_fault(host, this, Some("Client"), Some(msg)).map(|_| ())
    };
    let request = |host: &mut dyn Host, f: Option<&FunctionPtr>, uri: Option<&[u8]>| unsafe {
        let name = f.is_none().then_some(call.name);
        let doc = serialize_function_call(
            host,
            this,
            f,
            name,
            uri,
            call.args,
            call.version,
            call.headers,
        );
        take_raised(host, doc)
    };
    let mut parsed = |host: &mut dyn Host, response: Option<Value>, f: Option<&FunctionPtr>| {
        let Some(Value::Str(response)) = response else {
            return Ok((false, Value::Null));
        };
        let mut ret = Value::Null;
        encode_reset_ns();
        let ok = unsafe {
            parse_packet_soap(
                host,
                this,
                response.as_bytes(),
                f,
                &mut ret,
                output_headers.as_deref_mut(),
            )
        };
        encode_finish();
        ok.map(|ok| (ok, ret))
    };
    if let Some(sdl) = sdl {
        if let Some(f) = get_function(Some(sdl), call.name) {
            let binding = f.binding.get();
            let one_way = f.response_name.get().is_none()
                && f.response_parameters.borrow().is_none()
                && call.headers.is_none();
            let own = binding.as_ref().and_then(|b| b.location.get());
            let location = match location {
                Some(l) => l.to_vec(),
                None => own.map_or_else(Vec::new, |l| l.to_bytes().to_vec()),
            };
            let fnb = f.binding_attributes.get().filter(|_| f.is_soap());
            let (uri, action) = match &fnb {
                Some(b) => (b.input.ns.get(), b.soap_action.get()),
                None => (sdl.target_ns.get(), None),
            };
            let uri = uri.as_deref().map(|u| u.to_bytes());
            let action = action.as_deref().map_or(&b""[..], |a| a.to_bytes());
            let doc = request(host, Some(&f), uri)?;
            let response = do_request(host, call, doc, &location, action, one_way)?;
            (ok, ret) = parsed(host, response, Some(&f))?;
        } else {
            let msg = [
                b"Function (\"",
                call.name,
                b"\") is not a valid method for this service",
            ]
            .concat();
            client(host, &msg)?;
        }
    } else {
        match (client_prop(this, "uri"), location) {
            (Value::Str(uri), Some(location)) => {
                let uri = call_uri.unwrap_or(uri.as_bytes());
                let doc = request(host, None, Some(c_cut(uri)))?;
                let action = match action {
                    Some(a) => a.to_vec(),
                    None => [uri, b"#", call.name].concat(),
                };
                let response = do_request(host, call, doc, location, &action, false)?;
                (ok, ret) = parsed(host, response, None)?;
            }
            (Value::Str(_), None) => {
                client(host, b"Error could not find \"location\" property")?;
            }
            _ => client(host, b"Error finding \"uri\" property")?,
        }
    }

    let fault = client_prop(this, "__soap_fault");
    if matches!(fault, Value::Object(_)) {
        ret = fault;
    } else if !ok {
        ret = add_soap_fault(host, this, Some("Client"), Some(b"Unknown Error"))?;
    }
    if let (Value::Object(h), true, true) = (&ret, is_soap_fault(host, &ret), throws(this)) {
        return Err(Thrown::Object(h.clone()));
    }
    Ok(ret)
}

/// do_request: the response if there is one to read.
fn do_request(
    host: &mut dyn Host,
    call: &Outgoing,
    doc: Doc,
    location: &[u8],
    action: &[u8],
    one_way: bool,
) -> R<Option<Value>> {
    let this = call.this;
    let Some(buf) = (unsafe { dump(&doc) }) else {
        add_soap_fault(host, this, Some("HTTP"), Some(b"Error build soap request"))?;
        return Ok(None);
    };
    let buf = Value::str(buf);
    let trace = matches!(client_prop(this, "trace"), Value::Bool(true));
    if trace {
        set_client_prop(host, this, "__last_request", buf.clone());
    }
    let args = vec![
        buf,
        Value::str(c_cut(location)),
        Value::str(c_cut(action)),
        Value::Int(call.version as i64),
        Value::Bool(one_way),
    ];
    // (the document stays until the request is done, as php's does)
    let response = host.call_method(this, b"__dorequest", args)?;
    drop(doc);
    let faulty = matches!(client_prop(this, "__soap_fault"), Value::Object(_));
    if !matches!(response, Value::Str(_)) {
        if !faulty {
            let msg = b"SoapClient::__doRequest() returned non string value";
            add_soap_fault(host, this, Some("Client"), Some(msg))?;
        }
        return Ok(None);
    }
    if trace {
        set_client_prop(host, this, "__last_response", response.clone());
    }
    Ok((!faulty).then_some(response))
}

fn do_request_method(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    let bytes = |v: &Value| match v {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        _ => None,
    };
    let one_way = matches!(args[4], Value::Bool(true)) && features() & SOAP_WAIT_ONE_WAY_CALLS == 0;
    let Value::Int(version) = args[3] else {
        return Ok(Value::Null);
    };
    let r = make_http_soap_request(
        host,
        this,
        &args[0],
        &bytes(&args[1]).unwrap_or_default(),
        &bytes(&args[2]).unwrap_or_default(),
        version,
        bytes(&args[5]).as_deref(),
        one_way,
    )?;
    Ok(r.unwrap_or(Value::Null))
}
