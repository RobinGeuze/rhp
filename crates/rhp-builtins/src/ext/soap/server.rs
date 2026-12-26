//! soap.c's `SoapServer`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::{conv, mem, ArrayKey, ObjectHandle, PhpArray, Value};

use super::client::option_type;
use super::encoding::{c_cut, take_raised, R};
use super::serialize::{deserialize_function_call, dump, serialize_response_call};
use super::types::*;
use super::xml::{get_node, soap_xml_parse_memory, z};
use super::*;
use crate::ext::libxml::sys::{
    cstr, xmlCharEncodingHandler, xmlFindCharEncodingHandler, xmlGetIntSubset,
};
use crate::host::ObCall;
use crate::main::sapi::{header_op, HeaderOp};
use crate::{Host, Thrown};

pub(super) const SOAP_PERSISTENCE_SESSION: i64 = 1;
pub(super) const SOAP_PERSISTENCE_REQUEST: i64 = 2;
pub(super) const SOAP_FUNCTIONS_ALL: i64 = 999;

const SESSION_NAME: &[u8] = b"_bogus_session_name";

/// `soapHeader`
pub(super) struct SoapHeader {
    pub(super) function: Option<FunctionPtr>,
    pub(super) name: Option<Vec<u8>>,
    pub(super) must_understand: bool,
    pub(super) params: Vec<Value>,
    pub(super) retval: Value,
    pub(super) hdr: Option<Rc<FunctionHeader>>,
}

/// What a request is handled by.
#[derive(Clone)]
enum Handler {
    /// Lower-case names and the names as declared.
    Functions(Table2),
    AllFunctions,
    Class {
        name: Vec<u8>,
        args: Vec<Value>,
        persistence: i64,
    },
    Object(ObjectHandle),
}

type Table2 = Vec<(Vec<u8>, Vec<u8>)>;

/// `soapService`
struct Service {
    sdl: Option<SdlPtr>,
    handler: RefCell<Handler>,
    typemap: Option<Typemap>,
    version: i32,
    actor: Option<Vec<u8>>,
    uri: Vec<u8>,
    encoding: *mut xmlCharEncodingHandler,
    class_map: Option<PhpArray>,
    features: i64,
    send_errors: bool,
    trace: bool,
    last_response_body: RefCell<Option<Vec<u8>>>,
    /// The headers of the request in work, with those added to it.
    headers: RefCell<Option<Vec<SoapHeader>>>,
    handling: Cell<u32>,
}

impl Drop for Service {
    fn drop(&mut self) {
        if !self.encoding.is_null() {
            unsafe { crate::ext::libxml::sys::xmlCharEncCloseFunc(self.encoding) };
        }
    }
}

pub(super) fn call(
    host: &mut dyn Host,
    method: &str,
    this: &ObjectHandle,
    args: &[Value],
) -> R<Value> {
    if method == "__construct" {
        return construct(host, this, args);
    }
    let class = match method {
        "setClass" => Some(class_param(host, &args[0])?),
        _ => None,
    };
    let Some(service) = object_handlers::payload_of::<Service>(this) else {
        return Err(Thrown::error("Error", "Cannot fetch SoapServer object"));
    };
    match method {
        "setPersistence" => set_persistence(&service, args),
        "setClass" => {
            set_handler(
                &service,
                Handler::Class {
                    name: class.unwrap_or_default(),
                    args: args[1..].to_vec(),
                    persistence: SOAP_PERSISTENCE_REQUEST,
                },
            );
            Ok(Value::Null)
        }
        "setObject" => {
            if let Some(h) = object_handlers::object_of(&args[0]) {
                set_handler(&service, Handler::Object(h));
            }
            Ok(Value::Null)
        }
        "getFunctions" => get_functions(host, &service),
        "addFunction" => add_function(host, &service, &args[0]),
        "handle" => {
            let code = Code::begin(this, "Server");
            let r = handle(host, this, &service, args);
            if matches!(r, Err(Thrown::Exit(_))) {
                return r.map(|()| Value::Null);
            }
            if mem::has_oom() {
                // The VM reports it when this returns, and asks error_cb().
                return Ok(Value::Null);
            }
            code.end();
            r.map(|()| Value::Null)
        }
        "fault" => {
            let _code = Code::begin(this, "Server");
            with(|g| g.encoding.set(service.encoding));
            let text = |i: usize| conv::to_str(&args[i]).as_bytes().to_vec();
            let given = |i: usize| (i < args.len()).then(|| text(i));
            let fault = new_soap_fault(
                host,
                Some(&text(0)),
                Some(&text(1)),
                given(2).as_deref(),
                args.get(3).cloned(),
                given(4).as_deref(),
                &given(5).unwrap_or_default(),
            )?;
            soap_server_fault_ex(host, None, &fault, None)?;
            Err(bailout(host))
        }
        "addSoapHeader" => {
            let mut headers = service.headers.borrow_mut();
            let Some(headers) = headers.as_mut() else {
                return Err(Thrown::error(
                    "Error",
                    "SoapServer::addSoapHeader() may be called only during SOAP request processing",
                ));
            };
            headers.push(SoapHeader {
                function: None,
                name: None,
                must_understand: false,
                params: Vec::new(),
                retval: args[0].clone(),
                hdr: None,
            });
            Ok(Value::Null)
        }
        "__getLastResponse" => Ok(service
            .last_response_body
            .borrow()
            .as_ref()
            .map_or(Value::Null, |b| Value::str(b.clone()))),
        _ => Ok(Value::Null),
    }
}

/// setClass()'s class name, as declared.
fn class_param(host: &mut dyn Host, v: &Value) -> R<Vec<u8>> {
    let name = conv::to_str(v);
    if let Some(id) = host.resolve_class_autoload(name.as_bytes())? {
        return Ok(host
            .class_name(id)
            .unwrap_or_else(|| name.as_bytes().to_vec()));
    }
    let msg = [
        b"SoapServer::setClass(): Argument #1 ($class) must be a valid class name, \"",
        name.as_bytes(),
        b"\" given",
    ]
    .concat();
    Err(Thrown::type_error(
        rhp_values::text::lossless(&msg).into_owned(),
    ))
}

fn set_handler(service: &Service, h: Handler) {
    let old = service.handler.replace(h);
    drop(old);
}

/// zend_bailout(): the script ends, its exit status stays.
fn bailout(host: &dyn Host) -> Thrown {
    Thrown::Exit(host.exit_status())
}

fn construct(host: &mut dyn Host, this: &ObjectHandle, args: &[Value]) -> R<Value> {
    let options = match args.get(1) {
        Some(Value::Array(a)) => Some(a),
        _ => None,
    };
    let wsdl = match &args[0] {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        _ => None,
    };
    let bad = |msg: &str| {
        Thrown::error(
            "ValueError",
            format!("SoapServer::__construct(): Argument #2 ($options) {msg}"),
        )
    };
    let uri_required = "\"uri\" option is required when argument #1 ($wsdl) is null";
    if options.is_none() && wsdl.is_none() {
        return Err(bad(uri_required));
    }
    let mut version = SOAP_1_1;
    match opt(options, "soap_version") {
        None => {}
        Some(Value::Int(n @ 1..=2)) => version = n as i32,
        Some(Value::Int(_)) => {
            return Err(bad("\"soap_version\" option must be SOAP_1_1 or SOAP_1_2"));
        }
        Some(v) => return Err(option_type(host, "SoapServer", "soap_version", "int", &v)),
    }
    let string = |host: &mut dyn Host, name: &str| match opt(options, name) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(c_cut(s.as_bytes()).to_vec())),
        Some(v) => Err(option_type(host, "SoapServer", name, "string", &v)),
    };
    let mut uri = string(host, "uri")?;
    if uri.is_none() && wsdl.is_none() {
        return Err(bad(uri_required));
    }
    let actor = string(host, "actor")?;
    let mut service = Service {
        sdl: None,
        handler: RefCell::new(Handler::Functions(Vec::new())),
        typemap: None,
        version,
        actor,
        uri: Vec::new(),
        encoding: std::ptr::null_mut(),
        class_map: None,
        features: 0,
        send_errors: true,
        trace: false,
        last_response_body: RefCell::default(),
        headers: RefCell::default(),
        handling: Cell::new(0),
    };
    if let Some(name) = string(host, "encoding")? {
        service.encoding = unsafe { xmlFindCharEncodingHandler(z(&name).as_ptr()) };
        if service.encoding.is_null() {
            return Err(bad(&format!(
                "\"encoding\" option must be a valid encoding, \"{}\" given",
                rhp_values::text::lossless(&name)
            )));
        }
    }
    match opt(options, "classmap") {
        None => {}
        Some(Value::Array(a)) if only_string_keys(&a) => service.class_map = Some(a),
        Some(Value::Array(_)) => {
            return Err(bad("\"classmap\" option must be an associative array"));
        }
        Some(v) => return Err(option_type(host, "SoapServer", "classmap", "array", &v)),
    }
    let mut typemap_ht = None;
    match opt(options, "typemap") {
        None => {}
        Some(Value::Array(a)) => typemap_ht = Some(a).filter(|a| !a.is_empty()),
        Some(v) => return Err(option_type(host, "SoapServer", "typemap", "array", &v)),
    }
    let int = |host: &mut dyn Host, name: &str, default: i64| match opt(options, name) {
        None => Ok(default),
        Some(Value::Int(n)) => Ok(n),
        Some(v) => Err(option_type(host, "SoapServer", name, "int", &v)),
    };
    service.features = int(host, "features", 0)?;
    let mode = cache_mode(host);
    let cache_wsdl = int(host, "cache_wsdl", mode)?;
    let flag = |host: &mut dyn Host, name: &str, default: bool| match opt(options, name) {
        None => Ok(default),
        Some(Value::Bool(b)) => Ok(b),
        Some(Value::Int(n)) => Ok(n != 0),
        Some(v) => Err(option_type(host, "SoapServer", name, "bool", &v)),
    };
    service.send_errors = flag(host, "send_errors", true)?;
    service.trace = flag(host, "trace", false)?;

    let code = Code::begin(this, "Server");
    let r = (|| {
        if let Some(wsdl) = &wsdl {
            let sdl = sdl::get_sdl(host, this, wsdl, cache_wsdl)?;
            uri = uri.take().or_else(|| {
                // FIXME
                Some(sdl.target_ns.get().map_or_else(
                    || b"http://unknown-uri/".to_vec(),
                    |ns| ns.to_bytes().to_vec(),
                ))
            });
            service.sdl = Some(sdl);
        }
        service.uri = uri.unwrap_or_default();
        if let Some(ht) = &typemap_ht {
            service.typemap = create_typemap(host, service.sdl.as_deref(), ht)?;
        }
        object_handlers::set_payload(this, Rc::new(service));
        Ok(Value::Null)
    })();
    if !matches!(r, Err(Thrown::Exit(_))) {
        code.end();
    }
    r
}

fn set_persistence(service: &Service, args: &[Value]) -> R<Value> {
    let Handler::Class { persistence, .. } = &mut *service.handler.borrow_mut() else {
        return Err(Thrown::error(
            "Error",
            "SoapServer::setPersistence(): Persistence cannot be set when the SOAP server is used in function mode",
        ));
    };
    match args[0] {
        Value::Int(n @ SOAP_PERSISTENCE_SESSION..=SOAP_PERSISTENCE_REQUEST) => *persistence = n,
        _ => {
            return Err(Thrown::error(
                "ValueError",
                "SoapServer::setPersistence(): Argument #1 ($mode) must be either SOAP_PERSISTENCE_SESSION or SOAP_PERSISTENCE_REQUEST when the SOAP server is used in class mode",
            ))
        }
    }
    Ok(Value::Null)
}

fn get_functions(host: &mut dyn Host, service: &Service) -> R<Value> {
    let handler = service.handler.borrow().clone();
    let class = match handler {
        Handler::Functions(f) => {
            let mut out = PhpArray::new();
            for (_, name) in f {
                out.push(Value::str(name));
            }
            return Ok(Value::Array(out));
        }
        Handler::AllFunctions => {
            let mut out = PhpArray::new();
            if let Value::Array(a) = host.reflect_op(b"functions", &[])? {
                for v in a.values() {
                    if let Value::Array(names) = v {
                        names.values().for_each(|n| {
                            out.push(n.clone());
                        });
                    }
                }
            }
            return Ok(Value::Array(out));
        }
        Handler::Class { name, .. } => name,
        Handler::Object(h) => host
            .object_class_name(&Value::Object(h))
            .unwrap_or_default(),
    };
    host.reflect_op(b"methods_visible", &[Value::str(class)])
}

/// The function's name as it is declared.
fn declared_name(host: &mut dyn Host, name: &[u8]) -> R<Option<Vec<u8>>> {
    if !host.function_exists(name) {
        return Ok(None);
    }
    let info = host.reflect_op(b"fn", &[Value::str(name)])?;
    Ok(Some(match &info {
        Value::Array(a) => match opt(Some(a), "name") {
            Some(Value::Str(s)) => s.as_bytes().to_vec(),
            _ => name.to_vec(),
        },
        _ => name.to_vec(),
    }))
}

fn add_function(host: &mut dyn Host, service: &Service, functions: &Value) -> R<Value> {
    let update = |name: &[u8], declared: Vec<u8>| {
        let mut handler = service.handler.borrow_mut();
        if !matches!(&*handler, Handler::Functions(_)) {
            *handler = Handler::Functions(Vec::new());
        }
        if let Handler::Functions(ft) = &mut *handler {
            let lc = name.to_ascii_lowercase();
            match ft.iter_mut().find(|(k, _)| *k == lc) {
                Some(e) => e.1 = declared,
                None => ft.push((lc, declared)),
            }
        }
    };
    let functions_mode = matches!(
        &*service.handler.borrow(),
        Handler::Functions(_) | Handler::AllFunctions
    );
    match functions {
        Value::Array(a) => {
            if !functions_mode {
                return Ok(Value::Null);
            }
            for v in a.values() {
                let Value::Str(s) = crate::deref(v) else {
                    return Err(Thrown::type_error(
                        "SoapServer::addFunction(): Argument #1 ($functions) must contain only strings",
                    ));
                };
                match declared_name(host, s.as_bytes())? {
                    Some(d) => update(s.as_bytes(), d),
                    None => {
                        return Err(Thrown::type_error(format!(
                            "SoapServer::addFunction(): Function \"{}\" not found",
                            rhp_values::text::lossless(c_cut(s.as_bytes()))
                        )))
                    }
                }
            }
        }
        Value::Str(s) => match declared_name(host, s.as_bytes())? {
            Some(d) if functions_mode => update(s.as_bytes(), d),
            Some(_) => {}
            None => {
                return Err(Thrown::type_error(format!(
                    "SoapServer::addFunction(): Argument #1 ($functions) must be a valid function name, function \"{}\" not found",
                    rhp_values::text::lossless(c_cut(s.as_bytes()))
                )))
            }
        },
        Value::Int(SOAP_FUNCTIONS_ALL) => {
            docref(
                host,
                8192,
                b"Enabling all functions via SOAP_FUNCTIONS_ALL is deprecated since 8.4, due to possible security concerns. If all PHP functions should be enabled, the flattened return value of get_defined_functions() can be used",
            )?;
            if functions_mode {
                set_handler(service, Handler::AllFunctions);
            }
        }
        Value::Int(_) => {
            return Err(Thrown::error(
                "ValueError",
                "SoapServer::addFunction(): Argument #1 ($functions) must be SOAP_FUNCTIONS_ALL when an integer is passed",
            ))
        }
        v => {
            let given = crate::zend::zpp::zval_value_name(host, v);
            return Err(Thrown::type_error(format!(
                "SoapServer::addFunction(): Argument #1 ($functions) must be of type array|string|int, {given} given"
            )));
        }
    }
    Ok(Value::Null)
}

fn add_header(host: &mut dyn Host, line: &str) -> R<()> {
    header_op(host, HeaderOp::Replace(line.as_bytes(), 0)).map(|_| ())
}

/// `Content-Length`, or `Connection: close` when the output is compressed.
fn length_header(host: &mut dyn Host, len: usize) -> R<()> {
    if ini_long(host, b"zlib.output_compression") != 0 {
        add_header(host, "Connection: close")
    } else {
        add_header(host, &format!("Content-Length: {len}"))
    }
}

fn content_type(host: &mut dyn Host, version: i32) -> R<()> {
    add_header(
        host,
        if version == SOAP_1_2 {
            "Content-Type: application/soap+xml; charset=utf-8"
        } else {
            "Content-Type: text/xml; charset=utf-8"
        },
    )
}

fn server_var(host: &mut dyn Host, name: &str) -> Option<Vec<u8>> {
    let server = crate::deref(&host.global_var(b"_SERVER")?);
    let Value::Array(a) = server else {
        return None;
    };
    match opt(Some(&a), name) {
        Some(Value::Str(s)) => Some(s.as_bytes().to_vec()),
        _ => None,
    }
}

pub(super) fn soap_server_fault_ex(
    host: &mut dyn Host,
    function: Option<&FunctionPtr>,
    fault: &Value,
    hdr: Option<&SoapHeader>,
) -> R<()> {
    let version = soap_version();
    let headers = hdr.map_or(&[][..], std::slice::from_ref);
    let doc =
        unsafe { serialize_response_call(host, function, b"", None, fault, headers, version)? };
    let buf = doc.and_then(|d| unsafe { dump(&d) }).unwrap_or_default();
    // Want to return HTTP 500 but apache wants to over write our fault code
    // with their own handling... Figure this out later
    if server_var(host, "HTTP_USER_AGENT").as_deref() != Some(b"Shockwave Flash") {
        add_header(host, "HTTP/1.1 500 Internal Server Error")?;
    }
    length_header(host, buf.len())?;
    content_type(host, version)?;
    host.write_out(&buf);
    Ok(())
}

/// soap_server_fault_en: what is thrown is php's bailout.
pub(super) fn soap_server_fault(host: &mut dyn Host, code: &str, string: &str) -> Thrown {
    let (code, string) = (Some(code.as_bytes()), Some(string.as_bytes()));
    let fault = match new_soap_fault(host, code, string, None, None, None, b"en") {
        Ok(f) => f,
        Err(t) => return t,
    };
    match soap_server_fault_ex(host, None, &fault, None) {
        Ok(()) => bailout(host),
        Err(t) => t,
    }
}

/// The fault that a fatal error becomes, with the output until then.
pub(super) fn fault_of_error(host: &mut dyn Host, message: &[u8]) -> Option<Value> {
    let object = with(|g| g.error_object.borrow().clone());
    let silent = object
        .and_then(|o| object_handlers::payload_of::<Service>(&o))
        .is_some_and(|s| !s.send_errors);
    let code = with(|g| g.error_code.get()).unwrap_or("Server");
    let mut detail = None;
    let message = if silent {
        b"Internal Error"
    } else {
        // Get output buffer and send as fault details
        if matches!(host.output_control(ObCall::GetLength), Ok(Value::Int(n)) if n != 0) {
            detail = host.output_control(ObCall::GetContents).ok();
        }
        discard(host);
        message
    };
    new_soap_fault(
        host,
        Some(code.as_bytes()),
        Some(message),
        None,
        detail,
        None,
        b"en",
    )
    .ok()
}

fn discard(host: &mut dyn Host) {
    let _ = host.output_control(ObCall::Discard);
}

/// _soap_server_exception: sends a SoapFault or an Error; another exception
/// goes on.
fn server_exception(
    host: &mut dyn Host,
    service: &Service,
    function: Option<&FunctionPtr>,
    this: &ObjectHandle,
    t: Thrown,
) -> R<()> {
    let message = match &t {
        Thrown::Object(h) => {
            let v = Value::Object(h.clone());
            if is_soap_fault(host, &v) {
                return soap_server_fault_ex(host, function, &v, None);
            }
            if !is_a_value(host, &v, "Error") {
                return Err(t);
            }
            let m = encoding::raw_prop_deref(h, "message");
            crate::zend::zpp::zval_get_string(host, &m)?
        }
        Thrown::Error { class, message } if host.reflect_is_a(class.as_bytes(), b"Error") => {
            rhp_values::text::bytes(message).to_vec()
        }
        _ => return Err(t),
    };
    let message: &[u8] = if service.send_errors {
        &message
    } else {
        b"Internal Error"
    };
    let fault = add_soap_fault(host, this, Some("Server"), Some(message))?;
    soap_server_fault_ex(host, function, &fault, None)
}

/// The request's body, uncompressed; `None`: there is nothing to do.
fn request_body(host: &mut dyn Host) -> R<Option<Vec<u8>>> {
    let Some(body) = host.body_state().and_then(|b| b.buffered()) else {
        return Ok(None);
    };
    let Some(encoding) = server_var(host, "HTTP_CONTENT_ENCODING") else {
        return Ok(Some(body));
    };
    if !matches!(&encoding[..], b"gzip" | b"x-gzip" | b"deflate") {
        let msg = [
            b"Request is compressed with unknown compression '",
            c_cut(&encoding),
            b"'",
        ]
        .concat();
        docref(host, 2, &msg)?;
        return Ok(None);
    }
    // (zlib.inflate with a window of 47: what does not inflate ends it)
    let out = crate::ext::zlib::inflate_prefix(&body, 47);
    Ok(Some(out))
}

fn handle(host: &mut dyn Host, this: &ObjectHandle, service: &Service, args: &[Value]) -> R<()> {
    with(|g| g.soap_version.set(service.version));
    let arg = match args.first() {
        Some(Value::Str(s)) => Some(s.as_bytes().to_vec()),
        _ => None,
    };
    if arg.as_ref().is_some_and(|a| a.len() > i32::MAX as usize) {
        return Err(soap_server_fault(
            host,
            "Server",
            "Input string is too long",
        ));
    }
    let wsdl = host.request_info().is_some_and(|i| {
        i.method.as_deref() == Some(b"GET")
            && i.query_string
                .as_ref()
                .is_some_and(|q| q.eq_ignore_ascii_case(b"wsdl"))
    });
    if wsdl {
        let Some(sdl) = &service.sdl else {
            let msg = "WSDL generation is not supported yet";
            return Err(soap_server_fault(host, "Server", msg));
        };
        add_header(host, "Content-Type: text/xml; charset=utf-8")?;
        let source = sdl.source.get().map(|s| s.to_bytes().to_vec());
        let source = source.unwrap_or_default();
        let Some(stream) = host.stream_open_ctx(&source, b"rb", &Value::Null) else {
            return Err(soap_server_fault(host, "Server", "Couldn't find WSDL"));
        };
        while let Some(b) = host.stream_read(&stream, 8192).filter(|b| !b.is_empty()) {
            host.write_out(&b);
        }
        host.stream_close(&stream);
        return Ok(());
    }

    if !matches!(
        host.output_control(ObCall::StartDefault)?,
        Value::Bool(true)
    ) {
        return Err(docref_error(host, b"ob_start failed"));
    }
    let mut soap_action = None;
    let request = match arg {
        Some(arg) => arg,
        None => {
            let Some(body) = request_body(host)? else {
                return Ok(());
            };
            soap_action = server_var(host, "HTTP_SOAPACTION").filter(|a| !a.is_empty());
            body
        }
    };
    let Some(doc) = soap_xml_parse_memory(host, &request)? else {
        return Err(soap_server_fault(host, "Client", "Bad Request"));
    };
    drop(request);
    unsafe {
        if !xmlGetIntSubset(doc.0).is_null() {
            let env = get_node((*doc.0).children, b"Envelope");
            if !env.is_null() && !(*env).ns.is_null() {
                let href = cstr((*(*env).ns).href);
                if href == SOAP_1_1_ENV_NAMESPACE.as_bytes() {
                    with(|g| g.soap_version.set(SOAP_1_1));
                } else if href == SOAP_1_2_ENV_NAMESPACE.as_bytes() {
                    with(|g| g.soap_version.set(SOAP_1_2));
                }
            }
            let msg = "DTD are not supported by SOAP";
            return Err(soap_server_fault(host, "Server", msg));
        }
    }

    let old = Settings {
        sdl: service.sdl.clone(),
        encoding: service.encoding,
        class_map: service.class_map.clone(),
        typemap: service.typemap.clone(),
        features: service.features,
    }
    .set();
    let nested = service.headers.take();
    service.handling.set(service.handling.get() + 1);
    let r = answer(host, this, service, doc, soap_action.as_deref());
    service.handling.set(service.handling.get() - 1);
    let done = service.headers.replace(nested);
    drop(done);
    if !matches!(r, Err(Thrown::Exit(_))) {
        drop(old.set());
    }
    r
}

/// The request in `doc`, called and answered.
fn answer(
    host: &mut dyn Host,
    this: &ObjectHandle,
    service: &Service,
    doc: super::xml::Doc,
    soap_action: Option<&[u8]>,
) -> R<()> {
    let sdl = service.sdl.as_deref();
    let actor = service.actor.as_deref();
    let call = unsafe { deserialize_function_call(host, sdl, &doc, actor, soap_action) };
    drop(doc);
    let call = match call {
        Err(t @ Thrown::Exit(_)) => return Err(t),
        _ if mem::has_oom() => return Ok(()),
        Ok(call) => call,
        Err(t) => {
            discard(host);
            return server_exception(host, service, None, this, t);
        }
    };
    let function = call.function.as_ref();
    let count = call.headers.len();
    *service.headers.borrow_mut() = Some(call.headers);

    let handler = service.handler.borrow().clone();
    let r = (|| {
        let target = target(host, &handler)?;
        // Process soap headers
        for i in 0..count {
            let (name, params, must) = match &service.headers.borrow().as_ref().map(|h| &h[i]) {
                Some(h) => (
                    h.name.clone().unwrap_or_default(),
                    h.params.clone(),
                    h.must_understand,
                ),
                None => continue,
            };
            if has_function(host, &handler, &target, &name) {
                let v = invoke(host, &target, &name, &params)?;
                let fault = is_soap_fault(host, &v);
                let mut headers = service.headers.borrow_mut();
                if let Some(h) = headers.as_mut() {
                    h[i].retval = v.clone();
                }
                drop(headers);
                if fault {
                    discard(host);
                    let header = service.headers.borrow_mut().as_mut().map(|h| h.remove(i));
                    soap_server_fault_ex(host, function, &v, header.as_ref())?;
                    return Ok(None);
                }
            } else if must {
                let msg = "Header not understood";
                return Err(soap_server_fault(host, "MustUnderstand", msg));
            }
        }

        if !has_function(host, &handler, &target, &call.name) {
            let msg = [b"Function '", &call.name[..], b"' doesn't exist"].concat();
            return Err(error(host, &msg));
        }
        let ret = invoke(host, &target, &call.name, &call.params)?;
        if matches!(handler, Handler::Class { persistence, .. } if persistence != SOAP_PERSISTENCE_SESSION)
        {
            // (php lets go of the object here: its destructor may print)
            drop(target);
            host.run_released_destructors()?;
        }
        if is_soap_fault(host, &ret) {
            discard(host);
            soap_server_fault_ex(host, function, &ret, None)?;
            return Ok(None);
        }
        let name = match function.and_then(|f| f.response_name.get()) {
            Some(n) => n.to_bytes().to_vec(),
            None => [&call.name[..], b"Response"].concat(),
        };
        let headers = service.headers.take().unwrap_or_default();
        let uri = Some(&service.uri[..]);
        let doc = unsafe {
            serialize_response_call(host, function, &name, uri, &ret, &headers, call.version)
        };
        take_raised(host, doc).map(Some)
    })();
    let doc = match r {
        Ok(Some(doc)) => doc,
        Ok(None) => return Ok(()),
        Err(t @ Thrown::Exit(_)) => return Err(t),
        Err(t) => {
            discard(host);
            return server_exception(host, service, function, this, t);
        }
    };

    // Flush buffer
    discard(host);
    let Some(doc) = doc else {
        add_header(host, "HTTP/1.1 202 Accepted")?;
        return add_header(host, "Content-Length: 0");
    };
    let buf = unsafe { dump(&doc) }.unwrap_or_default();
    if buf.is_empty() {
        return Err(docref_error(host, b"Dump memory failed"));
    }
    content_type(host, call.version)?;
    length_header(host, buf.len())?;
    host.write_out(&buf);
    if service.trace {
        *service.last_response_body.borrow_mut() = Some(buf);
    }
    Ok(())
}

/// The object whose methods are called, if not functions are.
fn target(host: &mut dyn Host, handler: &Handler) -> R<Option<Value>> {
    let (name, args, persistence) = match handler {
        Handler::Object(h) => return Ok(Some(Value::Object(h.clone()))),
        Handler::Class {
            name,
            args,
            persistence,
        } => (name, args, *persistence),
        _ => return Ok(None),
    };
    let session = persistence == SOAP_PERSISTENCE_SESSION;
    let key = ArrayKey::from_bytes(SESSION_NAME);
    if session {
        // If persistent then set soap_obj from the previous created session (if available)
        let status = host.call_callable(&Value::str("session_status"), &[])?;
        // PHP_SESSION_NONE
        if matches!(status, Value::Int(1)) {
            host.call_callable(&Value::str("session_start"), &[])?;
        }
        if let Some(Value::Array(vars)) = host.global_var(b"_SESSION").map(|v| crate::deref(&v)) {
            if let Some(v @ Value::Object(_)) = vars.get(&key).map(crate::deref) {
                if is_class(host, &v, &String::from_utf8_lossy(name)) {
                    return Ok(Some(v));
                }
                if is_class(host, &v, "__PHP_Incomplete_Class") {
                    // See #51561, communicate limitation to user
                    return Err(soap_server_fault(
                        host,
                        "Server",
                        "SoapServer class was deserialized from the session prior to loading the class passed to SoapServer::setClass(). Start the session after loading all classes to resolve this issue.",
                    ));
                }
            }
        }
    }
    // If new session or something weird happned
    let v = host.reflect_new_instance(name, args.clone(), true)?;
    if session {
        // If session then update session hash with new object
        if let Some(r) = crate::ext::session::session_vars() {
            if let Value::Array(vars) = &mut *r.borrow_mut() {
                vars.insert(key, v.clone());
            }
        }
    }
    Ok(Some(v))
}

fn has_function(
    host: &mut dyn Host,
    handler: &Handler,
    target: &Option<Value>,
    name: &[u8],
) -> bool {
    let lc = name.to_ascii_lowercase();
    match (handler, target) {
        (_, Some(Value::Object(h))) => {
            let class = h.borrow().class;
            host.class_has_method(class, &lc) || host.class_has_method(class, b"__call")
        }
        (Handler::Functions(ft), _) => ft.iter().any(|(k, _)| *k == lc),
        _ => host.function_exists(&lc),
    }
}

/// call_user_function
fn invoke(host: &mut dyn Host, target: &Option<Value>, name: &[u8], params: &[Value]) -> R<Value> {
    let callable = match target {
        Some(o) => {
            let mut a = PhpArray::new();
            a.push(o.clone());
            a.push(Value::str(name));
            Value::Array(a)
        }
        None => Value::str(name),
    };
    if let Some(why) = host.check_callable(&callable)? {
        let mut msg = b"Invalid callback ".to_vec();
        if let Some(o) = target {
            msg.extend(host.object_class_name(o).unwrap_or_default());
            msg.extend_from_slice(b"::");
        }
        msg.extend_from_slice(name);
        msg.extend_from_slice(b", ");
        msg.extend_from_slice(&why.0);
        return Err(Thrown::error(
            "Error",
            rhp_values::text::lossless(&msg).into_owned(),
        ));
    }
    Ok(crate::deref(&host.call_callable(&callable, params)?))
}
