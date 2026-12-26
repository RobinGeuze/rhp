//! soap.c's messages: a call or a response written, a call read, and the
//! signatures `__getFunctions()` and `__getTypes()` show.

use std::rc::Rc;

use rhp_values::{mem, ArrayKey, ObjectHandle, PhpArray, Value};

use super::encoding::{
    encode_add_ns, encode_finish, encode_reset_ns, get_conversion, master_to_xml, master_to_zval,
    raw_prop, raw_prop_deref, set_name, Data, BOGUS, IS_ARRAY, IS_STRING, R,
};
use super::packet_soap::{bad_attributes, Parts};
use super::server::{soap_server_fault, SoapHeader};
use super::sys::*;
use super::types::*;
use super::xml::*;
use super::*;
use crate::ext::libxml::sys::*;
use crate::Host;

/// The elements among `node` and its later siblings.
pub(super) unsafe fn elements(mut node: Node) -> impl Iterator<Item = Node> {
    std::iter::from_fn(move || unsafe {
        while !node.is_null() {
            let cur = node;
            node = (*node).next;
            if (*cur).type_ == XML_ELEMENT_NODE {
                return Some(cur);
            }
        }
        None
    })
}

pub(super) unsafe fn children(node: Node) -> Node {
    if node.is_null() {
        node
    } else {
        (*node).children
    }
}

/// Whether an element `name` is among `node` and its later siblings.
pub(super) unsafe fn lexists(node: Node, name: &[u8]) -> bool {
    !node.is_null() && !get_node(node, name).is_null()
}

/// The child of `node` when it has just one.
pub(super) unsafe fn only_child(node: Node) -> Node {
    let c = (*node).children;
    if !c.is_null() && (*c).next.is_null() {
        c
    } else {
        std::ptr::null_mut()
    }
}

unsafe fn new_child(parent: Node, ns: *mut XmlNs, name: &[u8]) -> Node {
    xmlNewChild(parent, ns, zp(&z(name)), std::ptr::null())
}

unsafe fn new_doc_node(doc: *mut XmlDoc, name: &[u8]) -> Node {
    xmlNewDocNode(doc, std::ptr::null_mut(), zp(&z(name)), std::ptr::null())
}

unsafe fn new_ns(node: Node, href: &str, prefix: &str) -> *mut XmlNs {
    xmlNewNs(node, zp(&z(href.as_bytes())), zp(&z(prefix.as_bytes())))
}

unsafe fn put_ns(node: Node, ns: Option<&[u8]>) {
    let ns = encode_add_ns(node, ns);
    xmlSetNs(node, ns);
}

fn opt_bytes(s: &Option<Str>) -> Option<&[u8]> {
    s.as_deref().map(|s| s.to_bytes())
}

fn or_empty(s: Option<Str>) -> Str {
    s.unwrap_or_else(|| rcs(b""))
}

/// The document of a message with its envelope.
unsafe fn new_envelope(version: i32) -> (Doc, Node, *mut XmlNs) {
    let doc = Doc(xmlNewDoc(zp(c"1.0")));
    (*doc.0).charset = XML_CHAR_ENCODING_UTF8;
    (*doc.0).encoding = xmlStrdup(zp(c"UTF-8"));
    let envelope = new_doc_node(doc.0, b"Envelope");
    let ns = if version == SOAP_1_1 {
        new_ns(envelope, SOAP_1_1_ENV_NAMESPACE, "SOAP-ENV")
    } else {
        new_ns(envelope, SOAP_1_2_ENV_NAMESPACE, "env")
    };
    xmlSetNs(envelope, ns);
    xmlDocSetRootElement(doc.0, envelope);
    (doc, envelope, ns)
}

/// The namespaces of an encoded message.
unsafe fn encoded_envelope(envelope: Node, version: i32) {
    new_ns(envelope, XSD_NAMESPACE, "xsd");
    if version == SOAP_1_1 {
        new_ns(envelope, SOAP_1_1_ENC_NAMESPACE, "SOAP-ENC");
        encoding_style(envelope, (*envelope).ns, SOAP_1_1_ENC_NAMESPACE);
    } else {
        new_ns(envelope, SOAP_1_2_ENC_NAMESPACE, "enc");
    }
}

unsafe fn encoding_style(node: Node, ns: *mut XmlNs, style: &str) {
    if !node.is_null() {
        let style = z(style.as_bytes());
        xmlSetNsProp(node, ns, zp(c"encodingStyle"), zp(&style));
    }
}

/// xmlDocDumpMemory
pub(super) unsafe fn dump(doc: &Doc) -> Option<Vec<u8>> {
    let mut buf = std::ptr::null_mut();
    let mut size = 0;
    xmlDocDumpMemory(doc.0, &mut buf, &mut size);
    if buf.is_null() {
        return None;
    }
    let out = std::slice::from_raw_parts(buf, size.max(0) as usize).to_vec();
    rhp_xml_free(buf.cast());
    Some(out)
}

// ---- functions ----

pub(super) fn get_function(sdl: Option<&Sdl>, name: &[u8]) -> Option<FunctionPtr> {
    let sdl = sdl?;
    let lc = name.to_ascii_lowercase();
    let found = sdl.functions.borrow().find(&lc);
    found.or_else(|| sdl.requests.borrow().as_ref()?.find(&lc))
}

/// The first function without parameters (`params` NULL), or with the
/// parameters of the message.
unsafe fn get_doc_function(sdl: Option<&Sdl>, params: Node) -> Option<FunctionPtr> {
    let functions: Vec<FunctionPtr> = sdl?.functions.borrow().values().cloned().collect();
    functions.into_iter().find(|f| {
        let document = f.is_soap()
            && f.binding_attributes
                .get()
                .is_some_and(|b| b.style.get() == SOAP_DOCUMENT);
        if !document {
            return false;
        }
        let request = f.params(false);
        if params.is_null() || request.is_empty() {
            return params.is_null() && request.is_empty();
        }
        let mut node = params;
        for param in request {
            if node.is_null() {
                return false;
            }
            let name = cstr((*node).name);
            match param.element.get() {
                Some(e) => {
                    if or_empty(e.name.get()).to_bytes() != name {
                        return false;
                    }
                    let same = match (e.namens.get(), (*node).ns.is_null()) {
                        (Some(ns), false) => ns.to_bytes() == cstr((*(*node).ns).href),
                        (ns, none) => ns.is_none() && none,
                    };
                    if !same {
                        return false;
                    }
                }
                None if or_empty(param.name.get()).to_bytes() != name => return false,
                None => {}
            }
            node = (*node).next;
        }
        true
    })
}

fn get_param(
    function: Option<&FunctionPtr>,
    name: Option<&[u8]>,
    index: u64,
    response: bool,
) -> Option<Rc<SdlParam>> {
    let f = function?;
    let table = if response {
        &f.response_parameters
    } else {
        &f.request_parameters
    };
    let table = table.borrow();
    let table = table.as_ref()?;
    match name {
        Some(name) => table.find(name).or_else(|| {
            table
                .values()
                .find(|p| p.name.get().is_some_and(|n| n.to_bytes() == name))
                .cloned()
        }),
        None => table
            .iter()
            .find(|(k, _)| **k == Key::Index(index))
            .map(|(_, p)| p.clone()),
    }
}

// ---- reading a call ----

unsafe fn deserialize_parameters(
    host: &mut dyn Host,
    params: Node,
    function: Option<&FunctionPtr>,
) -> R<Vec<Value>> {
    let mut wanted = Vec::new();
    if let Some(f) = function {
        if f.request_parameters.borrow().is_none() {
            return Ok(Vec::new());
        }
        wanted = f.params(false);
        let name = |p: &SdlParam| or_empty(p.name.get());
        if wanted.iter().any(|p| lexists(params, name(p).to_bytes())) {
            let mut out = Vec::new();
            for p in &wanted {
                let val = if params.is_null() {
                    params
                } else {
                    get_node(params, name(p).to_bytes())
                };
                out.push(if val.is_null() {
                    // TODO: may be "nil" is not OK?
                    Value::Null
                } else {
                    master_to_zval(host, p.encode.get().as_ref(), val)?
                });
            }
            return Ok(out);
        }
    }
    let mut out = Vec::new();
    if params.is_null() {
        if !wanted.is_empty() {
            return Err(soap_server_fault(host, "Client", "Missing parameter"));
        }
        return Ok(out);
    }
    let count = elements(params).count();
    if let (1, Some(f)) = (count, function) {
        let document = f.is_soap()
            && f.binding_attributes
                .get()
                .is_some_and(|b| b.style.get() == SOAP_DOCUMENT);
        if document
            && wanted.is_empty()
            && cstr((*params).name) == or_empty(f.function_name.get()).to_bytes()
        {
            return Ok(out);
        }
    }
    if !mem::reserve(count.saturating_mul(16)) {
        return Ok(out);
    }
    for node in elements(params) {
        let enc = match function {
            None => None,
            Some(_) => match get_param(function, None, out.len() as u64, false) {
                Some(p) => p.encode.get(),
                None => {
                    let msg = "Error cannot find parameter";
                    return Err(soap_server_fault(host, "Client", msg));
                }
            },
        };
        out.push(master_to_zval(host, enc.as_ref(), node)?);
        if mem::has_oom() {
            return Ok(Vec::new());
        }
    }
    Ok(out)
}

/// The function of the first node's name in the soap body, else
/// get_doc_function(), and its name.
unsafe fn find_function(sdl: Option<&Sdl>, func: Node) -> (Option<FunctionPtr>, Vec<u8>) {
    let name = cs((*func).name);
    let mut function = get_function(sdl, &name);
    if let Some(f) = &function {
        let fnb = f.binding_attributes.get().filter(|_| f.is_soap());
        if fnb.is_some_and(|b| b.style.get() == SOAP_DOCUMENT)
            && (!(*func).children.is_null() || !f.params(false).is_empty())
        {
            function = None;
        }
    }
    let function = function.or_else(|| get_doc_function(sdl, func));
    let name = match &function {
        Some(f) => or_empty(f.function_name.get()).to_bytes().to_vec(),
        None => name,
    };
    (function, name)
}

fn find_function_using_soap_action(sdl: Option<&Sdl>, action: &[u8]) -> Option<FunctionPtr> {
    let sdl = sdl?;
    // The soap action may be a http-quoted string, in which case we're
    // removing the quotes here.
    let action = match action {
        [b'"', inner @ .., b'"'] => inner,
        [b'"', ..] => return None,
        a => a,
    };
    if action.is_empty() {
        return None;
    }
    let functions = sdl.functions.borrow();
    let found = functions.values().find(|f| {
        f.is_soap()
            && f.binding_attributes
                .get()
                .and_then(|b| b.soap_action.get())
                .is_some_and(|a| a.to_bytes() == action)
    });
    found.cloned()
}

/// A call that was read.
pub(super) struct Call {
    pub(super) function: Option<FunctionPtr>,
    pub(super) name: Vec<u8>,
    pub(super) params: Vec<Value>,
    pub(super) version: i32,
    pub(super) headers: Vec<SoapHeader>,
}

pub(super) unsafe fn deserialize_function_call(
    host: &mut dyn Host,
    sdl: Option<&Sdl>,
    request: &Doc,
    actor: Option<&[u8]>,
    soap_action: Option<&[u8]>,
) -> R<Call> {
    encode_reset_ns();
    let client = |host: &mut dyn Host, msg: &str| soap_server_fault(host, "Client", msg);

    // Get <Envelope> element
    let Some(env) = elements((*request.0).children).next() else {
        return Err(client(
            host,
            "looks like we got XML without \"Envelope\" element",
        ));
    };
    let is = |ns: &str| node_is_equal_ex(env, Some(b"Envelope"), Some(ns.as_bytes()));
    let (version, envelope_ns) = if is(SOAP_1_1_ENV_NAMESPACE) {
        (SOAP_1_1, SOAP_1_1_ENV_NAMESPACE)
    } else if is(SOAP_1_2_ENV_NAMESPACE) {
        (SOAP_1_2, SOAP_1_2_ENV_NAMESPACE)
    } else {
        return Err(soap_server_fault(host, "VersionMismatch", "Wrong Version"));
    };
    with(|g| g.soap_version.set(version));
    if let Some(msg) = bad_attributes(env, "Envelope", version, true) {
        return Err(client(host, &msg));
    }
    let parts = Parts::of(env, envelope_ns);
    if parts.body.is_null() {
        return Err(client(host, "Body must be present in a SOAP envelope"));
    }
    if let Some(msg) = bad_attributes(parts.body, "Body", version, version == SOAP_1_2) {
        return Err(client(host, &msg));
    }
    if !parts.rest.is_null() && version == SOAP_1_2 {
        let msg = "A SOAP 1.2 envelope can contain only Header and Body";
        return Err(client(host, msg));
    }

    // FIXME: the rest of body is ignored
    let func = elements((*parts.body).children).next();
    let mut function = soap_action.and_then(|a| find_function_using_soap_action(sdl, a));
    let mut name = function
        .as_ref()
        .map(|f| or_empty(f.function_name.get()).to_bytes().to_vec());
    match func {
        None => {
            if function.is_none() {
                function = get_doc_function(sdl, std::ptr::null_mut());
                let Some(f) = &function else {
                    let msg = "looks like we got \"Body\" without function call";
                    return Err(client(host, msg));
                };
                name = Some(or_empty(f.function_name.get()).to_bytes().to_vec());
            }
        }
        Some(func) => {
            check_encoding_style(host, func, version)?;
            if function.is_none() {
                let (f, n) = find_function(sdl, func);
                (function, name) = (f, Some(n));
            }
            if sdl.is_some() && function.is_none() {
                if version == SOAP_1_2 {
                    let (code, msg) = ("rpc:ProcedureNotPresent", "Procedure not present");
                    return Err(soap_server_fault(host, code, msg));
                }
                let msg = [b"Procedure '", cstr((*func).name), b"' not present"].concat();
                return Err(error(host, &msg));
            }
        }
    }

    let mut headers = Vec::new();
    if !parts.head.is_null() {
        if let Some(msg) = bad_attributes(parts.head, "Header", version, true) {
            return Err(client(host, &msg));
        }
        for node in elements((*parts.head).children) {
            let h = read_header(
                host,
                sdl,
                node,
                function.as_ref(),
                version,
                envelope_ns,
                actor,
            )?;
            headers.extend(h);
        }
    }

    // func is none when the function was resolved via SOAPAction and the Body is empty
    let params = match (func, &function) {
        (None, _) => std::ptr::null_mut(),
        (Some(n), Some(f)) if f.is_soap() => {
            let fnb = f.binding_attributes.get();
            if fnb.is_some_and(|b| b.style.get() == SOAP_RPC) {
                (*n).children
            } else {
                n
            }
        }
        (Some(n), _) => (*n).children,
    };
    let params = deserialize_parameters(host, params, function.as_ref())?;
    encode_finish();
    Ok(Call {
        function,
        name: name.unwrap_or_default(),
        params,
        version,
        headers,
    })
}

unsafe fn check_encoding_style(host: &mut dyn Host, node: Node, version: i32) -> R<()> {
    let (env, enc, code) = if version == SOAP_1_1 {
        (SOAP_1_1_ENV_NAMESPACE, SOAP_1_1_ENC_NAMESPACE, "Client")
    } else {
        (
            SOAP_1_2_ENV_NAMESPACE,
            SOAP_1_2_ENC_NAMESPACE,
            "DataEncodingUnknown",
        )
    };
    let attr = get_attribute_ex((*node).properties, b"encodingStyle", Some(env.as_bytes()));
    if !attr.is_null() && attr_content(attr) != enc.as_bytes() {
        return Err(soap_server_fault(host, code, "Unknown Data Encoding Style"));
    }
    Ok(())
}

unsafe fn read_header(
    host: &mut dyn Host,
    sdl: Option<&Sdl>,
    node: Node,
    function: Option<&FunctionPtr>,
    version: i32,
    envelope_ns: &str,
    actor: Option<&[u8]>,
) -> R<Option<SoapHeader>> {
    let ns = Some(envelope_ns.as_bytes());
    check_encoding_style(host, node, version)?;
    let (name, ours) = if version == SOAP_1_1 {
        (&b"actor"[..], &[SOAP_1_1_ACTOR_NEXT][..])
    } else {
        (
            &b"role"[..],
            &[SOAP_1_2_ACTOR_UNLIMATERECEIVER, SOAP_1_2_ACTOR_NEXT][..],
        )
    };
    let attr = get_attribute_ex((*node).properties, name, ns);
    if !attr.is_null() {
        let v = attr_content(attr);
        if !ours.iter().any(|o| o.as_bytes() == v) && actor != Some(v) {
            return Ok(None);
        }
    }
    let attr = get_attribute_ex((*node).properties, b"mustUnderstand", ns);
    let must_understand = if attr.is_null() {
        false
    } else {
        match attr_content(attr) {
            b"1" | b"true" => true,
            b"0" | b"false" => false,
            _ => {
                let msg = "mustUnderstand value is not boolean";
                return Err(soap_server_fault(host, "Client", msg));
            }
        }
    };
    let (hf, name) = find_function(sdl, node);
    let mut hdr = None;
    if let (None, Some(f)) = (&hf, function.filter(|f| f.is_soap())) {
        if let Some(fnb) = f.binding_attributes.get() {
            let key = if (*node).ns.is_null() {
                name.clone()
            } else {
                [cstr((*(*node).ns).href), b":", &name].concat()
            };
            hdr = fnb
                .input
                .headers
                .borrow()
                .as_ref()
                .and_then(|h| h.find(&key));
        }
    }
    let params = match &hdr {
        Some(hdr) => vec![master_to_zval(host, hdr.encode.get().as_ref(), node)?],
        None => {
            let mut from = node;
            if let Some(f) = hf.as_ref().filter(|f| f.is_soap()) {
                let fnb = f.binding_attributes.get();
                if fnb.is_some_and(|b| b.style.get() == SOAP_RPC) {
                    from = (*node).children;
                }
            }
            deserialize_parameters(host, from, hf.as_ref())?
        }
    };
    Ok(Some(SoapHeader {
        function: hf,
        name: Some(name),
        must_understand,
        params,
        retval: Value::Null,
        hdr,
    }))
}

// ---- writing ----

unsafe fn set_soap_header_attributes(h: Node, header: &ObjectHandle, version: i32) {
    if h.is_null() {
        return;
    }
    let v11 = version == SOAP_1_1;
    if matches!(raw_prop_deref(header, "mustUnderstand"), Value::Bool(true)) {
        if v11 {
            xmlSetProp(h, zp(c"SOAP-ENV:mustUnderstand"), zp(c"1"));
        } else {
            xmlSetProp(h, zp(c"env:mustUnderstand"), zp(c"true"));
        }
    }
    let actor = match raw_prop_deref(header, "actor") {
        Value::Str(s) => s.as_bytes().to_vec(),
        Value::Int(n) => {
            let uri = match (n, v11) {
                (SOAP_ACTOR_NEXT, true) => SOAP_1_1_ACTOR_NEXT,
                (SOAP_ACTOR_NEXT, false) => SOAP_1_2_ACTOR_NEXT,
                (SOAP_ACTOR_NONE, false) => SOAP_1_2_ACTOR_NONE,
                (SOAP_ACTOR_UNLIMATERECEIVER, false) => SOAP_1_2_ACTOR_UNLIMATERECEIVER,
                _ => return,
            };
            uri.as_bytes().to_vec()
        }
        _ => return,
    };
    let name = if v11 { c"SOAP-ENV:actor" } else { c"env:role" };
    xmlSetProp(h, zp(name), zp(&z(&actor)));
}

unsafe fn element_name(node: Node, parameter: Option<&Rc<SdlParam>>) {
    if let Some(e) = parameter.and_then(|p| p.element.get()) {
        let ns = encode_add_ns(node, opt_bytes(&e.namens.get()));
        set_name(node, or_empty(e.name.get()).to_bytes());
        xmlSetNs(node, ns);
    }
}

/// serialize_response_call2: the use of the message and the method's node.
#[allow(clippy::too_many_arguments)]
unsafe fn serialize_response_call2(
    host: &mut dyn Host,
    body: Node,
    function: Option<&FunctionPtr>,
    function_name: &[u8],
    uri: Option<&[u8]>,
    ret: &Data,
    version: i32,
    main: bool,
) -> R<(i32, Node)> {
    let mut method: Node = std::ptr::null_mut();
    let soap = function
        .filter(|f| f.is_soap())
        .and_then(|f| Some((f, f.binding_attributes.get()?)));
    let (style, use_) = match &soap {
        Some((f, fnb)) => {
            if fnb.style.get() == SOAP_RPC {
                let ns = encode_add_ns(body, opt_bytes(&fnb.output.ns.get()));
                if let Some(name) = f.response_name.get() {
                    method = new_child(body, ns, name.to_bytes());
                } else if f.response_parameters.borrow().is_some() {
                    let name = or_empty(f.function_name.get());
                    method = new_child(body, ns, name.to_bytes());
                }
            }
            (fnb.style.get(), fnb.output.use_.get())
        }
        None if main => {
            let ns = encode_add_ns(body, uri);
            method = new_child(body, ns, function_name);
            (SOAP_RPC, SOAP_ENCODED)
        }
        None => (SOAP_DOCUMENT, SOAP_LITERAL),
    };
    let count = function.map_or(1, |f| f.params(true).len());
    // (a function without a response has no node of its own)
    let rpc = |m: Node| if m.is_null() { body } else { m };

    if count == 1 {
        let parameter = get_param(function, None, 0, true);
        let p = parameter.as_ref();
        let ret = Some(ret);
        if style == SOAP_RPC {
            let method = rpc(method);
            if main && version == SOAP_1_2 {
                let ns = new_ns(body, RPC_SOAP12_NAMESPACE, "rpc");
                let result = new_child(method, ns, b"result");
                let param = serialize_parameter(host, p, ret, 0, Some(b"return"), use_, method)?;
                xmlNodeSetContent(result, (*param).name);
            } else {
                serialize_parameter(host, p, ret, 0, Some(b"return"), use_, method)?;
            }
        } else {
            let param = serialize_parameter(host, p, ret, 0, Some(b"return"), use_, body)?;
            if soap.is_some() {
                element_name(param, p);
            } else if cstr((*param).name) == b"return" {
                let ns = encode_add_ns(param, uri);
                set_name(param, function_name);
                xmlSetNs(param, ns);
            }
        }
    } else if let (true, Value::Array(a)) = (count > 1, &ret.v) {
        for (i, (key, data)) in a.iter().enumerate() {
            let (name, index) = match &key {
                ArrayKey::Str(s) => (Some(s.as_bytes()), 0),
                ArrayKey::Int(n) => (None, *n as u64),
            };
            let parameter = get_param(function, name.map(super::c_cut), index, true);
            let p = parameter.as_ref();
            let to = if style == SOAP_RPC { rpc(method) } else { body };
            let data = Data::slot(data);
            let param = serialize_parameter(host, p, Some(&data), i, name, use_, to)?;
            if style != SOAP_RPC && soap.is_some() {
                element_name(param, p);
            }
        }
    }
    if use_ == SOAP_ENCODED && version == SOAP_1_2 {
        encoding_style(method, (*body).ns, SOAP_1_2_ENC_NAMESPACE);
    }
    Ok((use_, method))
}

/// serialize_response_call: `None` for a function without a response.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn serialize_response_call(
    host: &mut dyn Host,
    function: Option<&FunctionPtr>,
    function_name: &[u8],
    uri: Option<&[u8]>,
    ret: &Value,
    headers: &[SoapHeader],
    version: i32,
) -> R<Option<Doc>> {
    encode_reset_ns();
    let (doc, envelope, ns) = new_envelope(version);
    let mut use_ = SOAP_LITERAL;
    let mut head: Node = std::ptr::null_mut();
    let body;
    if is_soap_fault(host, ret) {
        let fault = object_handlers::object_of(ret).expect("a SoapFault");
        let hf = raw_prop_deref(&fault, "headerfault");
        if let (Some(h), false) = (headers.first(), matches!(hf, Value::Null | Value::Undef)) {
            head = new_child(envelope, ns, b"Header");
            let faults = h.hdr.as_ref().map(|hdr| &hdr.headerfaults);
            let find = |key: &[u8]| faults?.borrow().as_ref()?.find(key);
            write_header(host, head, h, &hf, uri, version, &find, false)?;
        }
        body = new_child(envelope, ns, b"Body");
        use_ = write_fault(host, &doc, envelope, body, ns, function, &fault, version)?;
    } else {
        if !headers.is_empty() {
            head = new_child(envelope, ns, b"Header");
            let fnb = function
                .filter(|f| f.is_soap())
                .and_then(|f| f.binding_attributes.get());
            let find = |key: &[u8]| fnb.as_ref()?.output.headers.borrow().as_ref()?.find(key);
            for h in headers {
                if matches!(h.retval, Value::Null | Value::Undef) {
                    continue;
                }
                let v = h.retval.clone();
                if write_header(host, head, h, &v, uri, version, &find, true)? == SOAP_ENCODED {
                    use_ = SOAP_ENCODED;
                }
            }
            if (*head).children.is_null() {
                xmlUnlinkNode(head);
                xmlFreeNode(head);
            }
        }
        body = new_child(envelope, ns, b"Body");
        let ret = Data::temp(ret.clone());
        let (u, _) = serialize_response_call2(
            host,
            body,
            function,
            function_name,
            uri,
            &ret,
            version,
            true,
        )?;
        if u == SOAP_ENCODED {
            use_ = SOAP_ENCODED;
        }
    }
    if use_ == SOAP_ENCODED {
        encoded_envelope(envelope, version);
    }
    encode_finish();
    if function.is_some_and(|f| f.response_name.get().is_none())
        && (*body).children.is_null()
        && head.is_null()
    {
        return Ok(None);
    }
    Ok(Some(doc))
}

/// A header of the response with the value `v`; `find` knows the declared
/// ones.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
unsafe fn write_header(
    host: &mut dyn Host,
    head: Node,
    h: &SoapHeader,
    v: &Value,
    uri: Option<&[u8]>,
    version: i32,
    find: &dyn Fn(&[u8]) -> Option<Rc<FunctionHeader>>,
    attributes: bool,
) -> R<i32> {
    let mut enc = None;
    let mut use_ = SOAP_LITERAL;
    let mut ns = h
        .hdr
        .as_ref()
        .and_then(|h| h.ns.get())
        .map(|s| s.to_bytes().to_vec());
    let mut name = h.name.clone();
    let mut data = Data::temp(v.clone());
    let object = object_handlers::object_of(v).filter(|_| is_a_value(host, v, "SoapHeader"));
    if let Some(o) = &object {
        let mut key = Vec::new();
        if let Value::Str(s) = raw_prop_deref(o, "namespace") {
            key.extend_from_slice(s.as_bytes());
            key.push(b':');
            ns = Some(s.as_bytes().to_vec());
        }
        if let Value::Str(s) = raw_prop_deref(o, "name") {
            key.extend_from_slice(s.as_bytes());
            name = Some(s.as_bytes().to_vec());
        }
        if let Some(hdr) = find(&key) {
            enc = hdr.encode.get();
            use_ = hdr.use_.get();
        }
        data = Data::temp(raw_prop(o, "data"));
    }
    let (node, used) = if h.function.is_some() {
        let fname = h.name.as_deref().unwrap_or(b"");
        let f = h.function.as_ref();
        let (u, node) = serialize_response_call2(host, head, f, fname, uri, &data, version, false)?;
        (node, u)
    } else {
        let node = master_to_xml(host, enc.as_ref(), &data, use_, head)?;
        if let Some(name) = &name {
            set_name(node, name);
        }
        if ns.is_some() {
            put_ns(node, ns.as_deref());
        }
        (node, SOAP_LITERAL)
    };
    if let (true, Some(o)) = (attributes, &object) {
        set_soap_header_attributes(node, o, version);
    }
    Ok(used)
}

#[allow(clippy::too_many_arguments)]
unsafe fn write_fault(
    host: &mut dyn Host,
    doc: &Doc,
    envelope: Node,
    body: Node,
    ns: *mut XmlNs,
    function: Option<&FunctionPtr>,
    ret: &ObjectHandle,
    version: i32,
) -> R<i32> {
    let param = new_child(body, ns, b"Fault");
    let prop = |name: &str| raw_prop_deref(ret, name);
    let mut fault_ns = match prop("faultcodens") {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        _ => None,
    };
    let mut use_ = SOAP_LITERAL;
    let fault = function.and_then(|f| {
        let faults = f.faults.borrow();
        let faults = faults.as_ref()?;
        match prop("_name") {
            Value::Str(name) => faults.find(name.as_bytes()),
            _ if faults.len() == 1 => faults.first(),
            _ => None,
        }
    });
    let soap = function.is_some_and(|f| f.is_soap());
    let fb = fault
        .as_ref()
        .filter(|_| soap)
        .and_then(|f| f.binding_attributes.get());
    if let Some(fb) = &fb {
        use_ = fb.use_;
        if fault_ns.is_none() {
            fault_ns = opt_bytes(&fb.ns).map(<[u8]>::to_vec);
        }
    }
    let only = |t: &RefCell<Option<Table<Rc<SdlParam>>>>| {
        let t = t.borrow();
        let t = t.as_ref()?;
        if t.len() == 1 {
            t.first()
        } else {
            None
        }
    };
    let sparam = fault.as_ref().and_then(|f| only(&f.details));
    let element = sparam.as_ref().and_then(|p| p.element.get());
    if fault_ns.is_none() {
        fault_ns = element
            .as_ref()
            .and_then(|e| opt_bytes(&e.namens.get()).map(<[u8]>::to_vec));
    }

    let string = get_conversion(host, IS_STRING)?;
    let text = |host: &mut dyn Host, v: Value, parent: Node, name: &[u8]| -> R<Node> {
        let node = master_to_xml(host, Some(&string), &Data::temp(v), SOAP_LITERAL, parent)?;
        set_name(node, name);
        Ok(node)
    };
    let detail_name: &[u8];
    if version == SOAP_1_1 {
        if let v @ Value::Str(_) = prop("faultcode") {
            let node = new_doc_node(doc.0, b"faultcode");
            xmlAddChild(param, node);
            write_code(host, node, v, fault_ns.as_deref())?;
        }
        if let v @ Value::Str(_) = prop("faultstring") {
            text(host, v, param, b"faultstring")?;
        }
        if let v @ Value::Str(_) = prop("faultactor") {
            text(host, v, param, b"faultactor")?;
        }
        detail_name = b"detail";
    } else {
        if let v @ Value::Str(_) = prop("faultcode") {
            let node = new_child(param, ns, b"Code");
            let node = new_child(node, ns, b"Value");
            write_code(host, node, v, fault_ns.as_deref())?;
        }
        if let v @ Value::Str(_) = prop("faultstring") {
            let node = new_child(param, ns, b"Reason");
            let node = text(host, v, node, b"Text")?;
            xmlSetNs(node, ns);
            // xml:lang attribute is required for <Reason> in SOAP 1.2
            if let Value::Str(lang) = prop("lang") {
                xmlNodeSetLang(node, zp(&z(lang.as_bytes())));
            }
        }
        detail_name = b"env:Detail";
    }

    let mut detail = Some(prop("detail")).filter(|v| !matches!(v, Value::Null | Value::Undef));
    let Some(sparam) = sparam else {
        if let Some(v) = detail {
            serialize_zval(host, Some(&Data::temp(v)), None, detail_name, use_, param)?;
        }
        return Ok(use_);
    };
    let node = new_doc_node(doc.0, detail_name);
    xmlAddChild(param, node);
    if let (Some(Value::Object(h)), Some(e)) = (&detail, &element) {
        let props = host.object_props_mangled(h);
        let name = or_empty(e.name.get());
        if props.len() == 1 {
            if let Some(v) = props.get(&ArrayKey::from_bytes(name.to_bytes())) {
                detail = Some(crate::deref(v));
            }
        }
    }
    let detail = detail.map(Data::temp);
    let x = serialize_parameter(host, Some(&sparam), detail.as_ref(), 1, None, use_, node)?;
    if let Some(fnb) = function
        .filter(|_| soap)
        .and_then(|f| f.binding_attributes.get())
    {
        if fnb.style.get() == SOAP_RPC && element.is_none() {
            if let Some(ns) = fb.as_ref().and_then(|fb| fb.ns.clone()) {
                put_ns(x, Some(ns.to_bytes()));
            }
        } else {
            element_name(x, Some(&sparam));
        }
    }
    if use_ == SOAP_ENCODED && version == SOAP_1_2 {
        encoding_style(x, (*envelope).ns, SOAP_1_2_ENC_NAMESPACE);
    }
    Ok(use_)
}

/// The fault's code as `node`'s text, a QName with a namespace.
unsafe fn write_code(host: &mut dyn Host, node: Node, code: Value, ns: Option<&[u8]>) -> R<()> {
    let escaped = host.call_callable(&Value::str("htmlspecialchars"), &[code, Value::Int(0)])?;
    let code = z(rhp_values::conv::to_str(&escaped).as_bytes());
    let Some(ns) = ns else {
        xmlNodeSetContent(node, zp(&code));
        return Ok(());
    };
    let ns = encode_add_ns(node, Some(ns));
    let prefix = if ns.is_null() {
        std::ptr::null()
    } else {
        (*ns).prefix
    };
    let q = xmlBuildQName(zp(&code), prefix, std::ptr::null_mut(), 0);
    xmlNodeSetContent(node, q);
    // (without a prefix the name itself comes back)
    if !std::ptr::eq(q, zp(&code)) {
        rhp_xml_free(q.cast());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn serialize_function_call(
    host: &mut dyn Host,
    this: &ObjectHandle,
    function: Option<&FunctionPtr>,
    function_name: Option<&[u8]>,
    uri: Option<&[u8]>,
    arguments: &[Value],
    version: i32,
    soap_headers: Option<&PhpArray>,
) -> R<Doc> {
    encode_reset_ns();
    let (doc, envelope, ns) = new_envelope(version);
    let head = soap_headers.map(|_| new_child(envelope, ns, b"Header"));
    let body = new_child(envelope, ns, b"Body");
    let mut method: Node = std::ptr::null_mut();
    let fnb = function
        .filter(|f| f.is_soap())
        .and_then(|f| f.binding_attributes.get());
    let own_name = function.and_then(|f| f.request_name.get().or_else(|| f.function_name.get()));
    let own_name = opt_bytes(&own_name);
    let (style, mut use_) = match &fnb {
        Some(fnb) => {
            if fnb.style.get() == SOAP_RPC {
                let ns = encode_add_ns(body, opt_bytes(&fnb.input.ns.get()));
                method = new_child(body, ns, own_name.unwrap_or(b""));
            }
            (fnb.style.get(), fnb.input.use_.get())
        }
        None => {
            let style = match client_prop(this, "style") {
                Value::Int(n) => n as i32,
                _ => SOAP_RPC,
            };
            method = body;
            if style == SOAP_RPC {
                let ns = encode_add_ns(body, uri);
                if let Some(name) = function_name.or(own_name) {
                    method = new_child(body, ns, name);
                }
            }
            let literal =
                matches!(client_prop(this, "use"), Value::Int(n) if n == SOAP_LITERAL as i64);
            (style, if literal { SOAP_LITERAL } else { SOAP_ENCODED })
        }
    };

    let wanted = function.map_or(0, |f| f.params(false).len());
    for i in 0..arguments.len().max(wanted) {
        let parameter = get_param(function, None, i as u64, false);
        let p = parameter.as_ref();
        let v = arguments.get(i).map(Data::slot);
        let to = if style == SOAP_RPC { method } else { body };
        let param = serialize_parameter(host, p, v.as_ref(), i, None, use_, to)?;
        if style == SOAP_DOCUMENT && fnb.is_some() {
            element_name(param, p);
        }
    }

    if let (Some(head), Some(soap_headers)) = (head, soap_headers) {
        for header in soap_headers.values() {
            let header = crate::deref(header);
            let Some(o) = object_handlers::object_of(&header)
                .filter(|_| is_a_value(host, &header, "SoapHeader"))
            else {
                continue;
            };
            let (Value::Str(name), Value::Str(ns)) =
                (raw_prop_deref(&o, "name"), raw_prop_deref(&o, "namespace"))
            else {
                continue;
            };
            let mut hdr_use = SOAP_LITERAL;
            let mut enc = None;
            let hdr = fnb.as_ref().and_then(|fnb| {
                let key = [ns.as_bytes(), b":", name.as_bytes()].concat();
                fnb.input.headers.borrow().as_ref()?.find(&key)
            });
            if let Some(hdr) = hdr {
                hdr_use = hdr.use_.get();
                enc = hdr.encode.get();
                if hdr_use == SOAP_ENCODED {
                    use_ = SOAP_ENCODED;
                }
            }
            let data = Data::temp(raw_prop(&o, "data"));
            let h = if matches!(data.v, Value::Null | Value::Undef) {
                let h = new_doc_node(doc.0, name.as_bytes());
                xmlAddChild(head, h);
                h
            } else {
                let h = master_to_xml(host, enc.as_ref(), &data, hdr_use, head)?;
                set_name(h, name.as_bytes());
                h
            };
            put_ns(h, Some(super::c_cut(ns.as_bytes())));
            set_soap_header_attributes(h, &o, version);
        }
    }

    if use_ == SOAP_ENCODED {
        encoded_envelope(envelope, version);
        if version == SOAP_1_2 {
            encoding_style(method, (*envelope).ns, SOAP_1_2_ENC_NAMESPACE);
        }
    }
    encode_finish();
    Ok(doc)
}

unsafe fn serialize_parameter(
    host: &mut dyn Host,
    param: Option<&Rc<SdlParam>>,
    val: Option<&Data>,
    index: usize,
    name: Option<&[u8]>,
    style: i32,
    parent: Node,
) -> R<Node> {
    let mut name = name.map(<[u8]>::to_vec);
    let mut own = None;
    if let Some(Value::Object(h)) = val.map(|v| &v.v) {
        if is_class(host, &Value::Object(h.clone()), "SoapParam") {
            if let Value::Str(n) = raw_prop_deref(h, "param_name") {
                own = Some(Data::temp(raw_prop(h, "param_data")));
                name = Some(n.as_bytes().to_vec());
            }
        }
    }
    let val = own.as_ref().or(val);
    let name = match param.and_then(|p| p.name.get()) {
        Some(n) => n.to_bytes().to_vec(),
        None => name.unwrap_or_else(|| format!("param{index}").into_bytes()),
    };
    serialize_zval(host, val, param, &name, style, parent)
}

unsafe fn serialize_zval(
    host: &mut dyn Host,
    val: Option<&Data>,
    param: Option<&Rc<SdlParam>>,
    name: &[u8],
    style: i32,
    parent: Node,
) -> R<Node> {
    let mut default = None;
    let enc = param.and_then(|p| p.encode.get());
    if let (None, Some(e)) = (val, param.and_then(|p| p.element.get())) {
        let def = e.def.get().filter(|_| !e.nillable.get());
        default = e
            .fixed
            .get()
            .or(def)
            .map(|s| Data::temp(Value::str(s.to_bytes())));
    }
    let null = Data::null();
    let val = val.or(default.as_ref()).unwrap_or(&null);
    let node = master_to_xml(host, enc.as_ref(), val, style, parent)?;
    if !node.is_null() && matches!(cstr((*node).name), b"" | b"BOGUS") {
        set_name(node, name);
    }
    debug_assert!(!BOGUS.is_null());
    Ok(node)
}

// ---- signatures ----

fn encode_name(e: &Option<EncodePtr>) -> Option<Vec<u8>> {
    e.as_ref()?.type_str().map(<[u8]>::to_vec)
}

pub(super) fn function_to_string(f: &SdlFunction) -> Vec<u8> {
    let list = |params: &[Rc<SdlParam>]| {
        let mut out = Vec::new();
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                out.extend_from_slice(b", ");
            }
            out.extend(encode_name(&p.encode.get()).unwrap_or_else(|| b"UNKNOWN".to_vec()));
            out.extend_from_slice(b" $");
            out.extend_from_slice(or_empty(p.name.get()).to_bytes());
        }
        out
    };
    let mut buf = match &f.params(true)[..] {
        [] => b"void ".to_vec(),
        [p] => {
            let mut t = encode_name(&p.encode.get()).unwrap_or_else(|| b"UNKNOWN".to_vec());
            t.push(b' ');
            t
        }
        many => [b"list(", &list(many)[..], b") "].concat(),
    };
    buf.extend_from_slice(or_empty(f.function_name.get()).to_bytes());
    buf.push(b'(');
    buf.extend(list(&f.params(false)));
    buf.push(b')');
    buf
}

fn model_to_string(model: &ContentModel, buf: &mut Vec<u8>, level: usize) {
    match model.kind.get() {
        ContentKind::Element => {
            if let Some(e) = &model.element {
                type_to_string(e, buf, level);
            }
            buf.extend_from_slice(b";\n");
        }
        ContentKind::Any => {
            buf.resize(buf.len() + level, b' ');
            buf.extend_from_slice(b"<anyXML> any;\n");
        }
        ContentKind::Sequence | ContentKind::All | ContentKind::Choice => {
            for m in model.content.borrow().iter() {
                rhp_values::stack::deep(|| model_to_string(m, buf, level));
            }
        }
        ContentKind::Group => {
            if let Some(m) = model.group_model() {
                rhp_values::stack::deep(|| model_to_string(&m, buf, level));
            }
        }
        ContentKind::GroupRef => {}
    }
}

pub(super) fn type_to_string(t: &SdlType, buf: &mut Vec<u8>, level: usize) {
    let spaces = vec![b' '; level];
    buf.extend_from_slice(&spaces);
    let name = or_empty(t.name.get());
    let name = name.to_bytes();
    let names = |buf: &mut Vec<u8>, sep: &[u8]| {
        if t.elements.borrow().is_some() {
            buf.extend_from_slice(b" {");
            for e in t.elements() {
                buf.extend_from_slice(sep);
                buf.extend_from_slice(or_empty(e.name.get()).to_bytes());
            }
            buf.push(b'}');
        }
    };
    let encode = t.encode.get();
    match t.kind.get() {
        TypeKind::Simple => {
            match &encode {
                Some(e) => buf.extend_from_slice(e.type_str().unwrap_or(b"")),
                None => buf.extend_from_slice(b"anyType"),
            }
            buf.push(b' ');
            buf.extend_from_slice(name);
            let r = t.restrictions.borrow();
            if let Some(e) = r.as_ref().and_then(|r| r.enumeration.as_ref()) {
                let keys: Vec<&[u8]> = e.iter().filter_map(|(k, _)| k.str()).collect();
                buf.extend_from_slice(b" {");
                buf.extend(keys.join(&b", "[..]));
                buf.push(b'}');
            }
        }
        TypeKind::List => {
            buf.extend_from_slice(b"list ");
            buf.extend_from_slice(name);
            names(buf, b"");
        }
        TypeKind::Union => {
            buf.extend_from_slice(b"union ");
            buf.extend_from_slice(name);
            names(buf, b",");
        }
        TypeKind::Complex | TypeKind::Restriction | TypeKind::Extension => {
            if matches!(&encode, Some(e) if e.ty == IS_ARRAY || e.ty == SOAP_ENC_ARRAY) {
                return array_to_string(t, name, buf);
            }
            buf.extend_from_slice(b"struct ");
            buf.extend_from_slice(name);
            buf.extend_from_slice(b" {\n");
            if t.kind.get() != TypeKind::Complex {
                if let Some(first) = &encode {
                    if has_value(first.clone()) {
                        buf.extend_from_slice(&spaces);
                        buf.push(b' ');
                        buf.extend_from_slice(first.type_str().unwrap_or(b""));
                        buf.extend_from_slice(b" _;\n");
                    }
                }
            }
            if let Some(m) = t.model.get() {
                rhp_values::stack::deep(|| model_to_string(&m, buf, level + 1));
            }
            for a in t.attributes.borrow().iter().flat_map(|t| t.values()) {
                buf.extend_from_slice(&spaces);
                buf.push(b' ');
                buf.extend(encode_name(&a.encode.get()).unwrap_or_else(|| b"UNKNOWN".to_vec()));
                buf.push(b' ');
                buf.extend_from_slice(or_empty(a.name.get()).to_bytes());
                buf.extend_from_slice(b";\n");
            }
            buf.extend_from_slice(&spaces);
            buf.push(b'}');
        }
    }
}

/// Whether the chain of base types ends in one with a value.
fn has_value(mut enc: EncodePtr) -> bool {
    loop {
        let Some(t) = enc.sdl_type() else { return true };
        let next = t.encode.get();
        if next.as_ref().is_some_and(|n| Rc::ptr_eq(n, &enc))
            || matches!(
                t.kind.get(),
                TypeKind::Simple | TypeKind::List | TypeKind::Union
            )
        {
            return true;
        }
        match next {
            Some(n) => enc = n,
            None => return false,
        }
    }
}

fn array_to_string(t: &SdlType, name: &[u8], buf: &mut Vec<u8>) {
    let extra = |ns: &str, attr: &str, key: &str| {
        let a = t.attribute(format!("{ns}:{attr}").as_bytes())?;
        a.extra(format!("{WSDL_NAMESPACE}:{key}").as_bytes())
    };
    if let Some(ext) = extra(SOAP_1_1_ENC_NAMESPACE, "arrayType", "arrayType") {
        let val = ext.val.to_bytes();
        let end = val.iter().position(|&b| b == b'[');
        let ty = &val[..end.unwrap_or(val.len())];
        buf.extend_from_slice(if ty.is_empty() { b"anyType" } else { ty });
        buf.push(b' ');
        buf.extend_from_slice(name);
        if let Some(end) = end {
            buf.extend_from_slice(&val[end..]);
        }
        return;
    }
    if let Some(ext) = extra(SOAP_1_2_ENC_NAMESPACE, "itemType", "itemType") {
        buf.extend_from_slice(ext.val.to_bytes());
    } else {
        let only = t.only_element().and_then(|e| encode_name(&e.encode.get()));
        buf.extend(only.unwrap_or_else(|| b"anyType".to_vec()));
    }
    buf.push(b' ');
    buf.extend_from_slice(name);
    match extra(SOAP_1_2_ENC_NAMESPACE, "arraySize", "itemType") {
        Some(ext) => {
            buf.push(b'[');
            buf.extend_from_slice(ext.val.to_bytes());
            buf.push(b']');
        }
        None => buf.extend_from_slice(b"[]"),
    }
}
