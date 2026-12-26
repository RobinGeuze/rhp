//! ext/soap/php_sdl.c: the encoders of a WSDL document's types, and the
//! document itself read into an [`Sdl`]. The cache is in [`super::sdl_cache`].

use std::cell::RefCell;
use std::rc::Rc;

use rhp_values::{ObjectHandle, PhpArray, Value};

use super::encoding::{DEFAULTS, R};
use super::schema::{load_schema, schema_location_construct_uri, schema_pass2};
use super::types::*;
use super::xml::*;
use super::*;
use crate::ext::libxml::sys::*;
use crate::{Host, Thrown};

/// `sdlCtx`
pub(crate) struct SdlCtx {
    pub(crate) sdl: SdlPtr,
    pub(crate) docs: RefCell<Vec<(Vec<u8>, Doc)>>,
    messages: RefCell<Table<Node>>,
    bindings: RefCell<Table<Node>>,
    port_types: RefCell<Table<Node>>,
    services: RefCell<Table<Node>>,
    pub(crate) attributes: RefCell<Table<Rc<SdlAttribute>>>,
    pub(crate) attribute_groups: RefCell<Table<SdlTypePtr>>,
    /// The stream context whose headers are replaced, and those headers.
    old_header: RefCell<Option<(Value, Value)>>,
    headers_to_keep: i64,
}

pub(crate) unsafe fn get_encoder_from_prefix(
    sdl: Option<&Sdl>,
    node: Node,
    ty: &[u8],
) -> Option<EncodePtr> {
    let (cptype, ns) = parse_namespace(ty);
    let nsptr = search_ns(node, &ns);
    if nsptr.is_null() {
        return get_encoder_ex(sdl, ty);
    }
    let href = cs((*nsptr).href);
    get_encoder(sdl, Some(&href), cptype.to_bytes())
        .or_else(|| get_encoder_ex(sdl, cptype.to_bytes()))
}

unsafe fn get_element(sdl: &Sdl, node: Node, ty: &[u8]) -> Option<SdlTypePtr> {
    let (cptype, ns) = parse_namespace(ty);
    let nsptr = search_ns(node, &ns);
    if nsptr.is_null() {
        return sdl.element(ty);
    }
    let local = cptype.to_bytes();
    sdl.element(&[cstr((*nsptr).href), b":", local].concat())
        // (php looks for as much of the whole name as the local name is long)
        .or_else(|| sdl.element(&ty[..local.len()]))
}

fn is_enc_namespace(ns: &[u8]) -> bool {
    ns == SOAP_1_1_ENC_NAMESPACE.as_bytes() || ns == SOAP_1_2_ENC_NAMESPACE.as_bytes()
}

/// The XSD type of the same name, for a type of a SOAP encoding namespace.
pub(super) fn xsd_encoder(ns: &[u8], ty: &[u8]) -> Option<EncodePtr> {
    if !is_enc_namespace(ns) {
        return None;
    }
    get_encoder_ex(None, &[XSD_NAMESPACE.as_bytes(), b":", ty].concat())
}

pub(crate) fn get_encoder(sdl: Option<&Sdl>, ns: Option<&[u8]>, ty: &[u8]) -> Option<EncodePtr> {
    let ns = ns.unwrap_or(b"");
    let nscat = [ns, b":", ty].concat();
    if let Some(e) = get_encoder_ex(sdl, &nscat) {
        return Some(e);
    }
    let enc = xsd_encoder(ns, ty)?;
    let Some(sdl) = sdl else { return Some(enc) };
    let mut new = Encode::new(
        enc.ty,
        enc.type_str.clone(),
        Some(rcs(ns)),
        enc.to_zval,
        enc.to_xml,
    );
    new.clark_notation = enc.clark_notation.clone();
    let new = Rc::new(new);
    sdl.update_encoder(&nscat, new.clone());
    Some(new)
}

pub(crate) fn get_encoder_ex(sdl: Option<&Sdl>, nscat: &[u8]) -> Option<EncodePtr> {
    DEFAULTS
        .with(|d| d.by_name(nscat))
        .or_else(|| sdl?.encoder(nscat))
}

fn error(host: &mut dyn Host, parts: &[&[u8]]) -> Thrown {
    let mut msg = b"Parsing WSDL: ".to_vec();
    for p in parts {
        msg.extend_from_slice(p);
    }
    soap_error(host, &msg)
}

unsafe fn is_wsdl_element(host: &mut dyn Host, node: Node) -> R<bool> {
    let ns = (*node).ns;
    if ns.is_null() || cstr((*ns).href) == WSDL_NAMESPACE.as_bytes() {
        return Ok(true);
    }
    if (*node).type_ == XML_ELEMENT_NODE {
        let attr = get_attribute_ex(
            (*node).properties,
            b"required",
            Some(WSDL_NAMESPACE.as_bytes()),
        );
        if matches!(attr_text(attr), Some(b"1" | b"true")) {
            let href = cs((*ns).href);
            return Err(error(
                host,
                &[b"Unknown required WSDL extension '", &href, b"'"],
            ));
        }
    }
    Ok(false)
}

/// `is_wsdl_element(node) && !node_is_equal(node, "documentation")` is an
/// error.
unsafe fn no_other_element(host: &mut dyn Host, node: Node) -> R<()> {
    if is_wsdl_element(host, node)? && !node_is_equal(node, b"documentation") {
        return Err(unexpected(host, node));
    }
    Ok(())
}

unsafe fn unexpected(host: &mut dyn Host, node: Node) -> Thrown {
    let name = cs((*node).name);
    error(host, &[b"Unexpected WSDL element <", &name, b">"])
}

const REDACT_AUTHORIZATION: (i64, &[u8]) = (WSDL_HEADER_KEEP_AUTHORIZATION, b"authorization:");
const REDACT_PROXY_AUTH: (i64, &[u8]) = (
    WSDL_HEADER_KEEP_PROXY_AUTHORIZATION,
    b"proxy-authorization:",
);
const REDACT_COOKIE: (i64, &[u8]) = (WSDL_HEADER_KEEP_COOKIES, b"cookie:");

/// The header lines without those `keep` does not have; `None`: they are
/// all kept. As for a recipient (RFC 9112), a bare LF ends a line too.
fn redact(headers: &[u8], keep: i64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut found = false;
    for line in headers.split_inclusive(|&b| b == b'\n') {
        let secret = [REDACT_AUTHORIZATION, REDACT_PROXY_AUTH, REDACT_COOKIE]
            .iter()
            .any(|(bit, name)| {
                keep & bit == 0
                    && line.len() >= name.len()
                    && line[..name.len()].eq_ignore_ascii_case(name)
            });
        if secret {
            found = true;
        } else {
            out.extend_from_slice(line);
        }
    }
    found.then_some(out)
}

/// `scheme://host:port` of a URL, without the scheme's own port.
fn server_of(uri: &[u8]) -> Option<&[u8]> {
    let s = uri.windows(3).position(|w| w == b"://")?;
    let end = uri[s + 3..]
        .iter()
        .position(|&b| b == b'/')
        .map_or(uri.len(), |p| s + 3 + p);
    Some(&uri[..end])
}

/// Before a document is loaded: another server than the WSDL's does not
/// get its credentials.
pub(crate) fn sdl_set_uri_credentials(host: &mut dyn Host, cx: &SdlCtx, uri: &[u8]) -> R<()> {
    let source = cx.sdl.source.get().unwrap_or_else(|| rcs(b""));
    let (Some(mut a), Some(mut b)) = (server_of(source.to_bytes()), server_of(uri)) else {
        return Ok(());
    };
    if a.len() != b.len() {
        for s in [&mut a, &mut b] {
            // http://...:80/
            if s.len() > 11 && s[4] == b':' && s.ends_with(b":80") {
                *s = &s[..s.len() - 3];
            }
            // https://...:443/
            if s.len() > 13 && s[4] == b's' && s.ends_with(b":443") {
                *s = &s[..s.len() - 4];
            }
        }
    }
    if a == b {
        return Ok(());
    }
    // another server. clear authentication credentials
    let Some(context) = crate::ext::libxml::stream_context() else {
        return Ok(());
    };
    let Some(header) = context_option(host, &context, b"http", b"header") else {
        return Ok(());
    };
    let flat = match &header {
        Value::Str(s) => s.as_bytes().to_vec(),
        Value::Array(a) => {
            let lines: Vec<Vec<u8>> = a
                .values()
                .filter_map(|v| match v {
                    Value::Str(s) if !s.as_bytes().is_empty() => Some(s.as_bytes().to_vec()),
                    _ => None,
                })
                .collect();
            lines.join(&b"\r\n"[..])
        }
        _ => return Ok(()),
    };
    if let Some(kept) = redact(&flat, cx.headers_to_keep) {
        *cx.old_header.borrow_mut() = Some((context.clone(), header));
        host.stream_context_set_option(&context, b"http", b"header", Value::str(kept));
    }
    Ok(())
}

pub(crate) fn sdl_restore_uri_credentials(host: &mut dyn Host, cx: &SdlCtx) -> R<()> {
    if let Some((context, header)) = cx.old_header.take() {
        host.stream_context_set_option(&context, b"http", b"header", header);
    }
    Ok(())
}

unsafe fn load_wsdl_ex(host: &mut dyn Host, uri: &[u8], cx: &SdlCtx, include: bool) -> R<()> {
    if cx.docs.borrow().iter().any(|(k, _)| k == uri) {
        return Ok(());
    }
    sdl_set_uri_credentials(host, cx, uri)?;
    let wsdl = soap_xml_parse_file(host, &z(uri));
    sdl_restore_uri_credentials(host, cx)?;
    let Some(wsdl) = wsdl? else {
        let last = xmlGetLastError().as_ref();
        let msg = match last {
            Some(e) => {
                let m = if e.message.is_null() {
                    Vec::new()
                } else {
                    cs(e.message.cast())
                };
                [b"Couldn't load from '", uri, b"' : ", &m[..]].concat()
            }
            None => [b"Couldn't load from '", uri, b"'"].concat(),
        };
        return Err(error(host, &[&msg]));
    };
    let root = (*wsdl.0).children;
    cx.docs.borrow_mut().push((uri.to_vec(), wsdl));

    let definitions = get_node_ex(root, b"definitions", Some(WSDL_NAMESPACE.as_bytes()));
    if definitions.is_null() {
        if include {
            let schema = get_node_ex(root, b"schema", Some(XSD_NAMESPACE.as_bytes()));
            if !schema.is_null() {
                return load_schema(host, cx, schema);
            }
        }
        return Err(error(
            host,
            &[b"Couldn't find <definitions> in '", uri, b"'"],
        ));
    }

    if !include {
        let tns = get_attribute((*definitions).properties, b"targetNamespace");
        if !tns.is_null() {
            cx.sdl.target_ns.set(Some(rcs(attr_content(tns))));
        }
    }

    let mut trav = (*definitions).children;
    while !trav.is_null() {
        let node = trav;
        trav = (*trav).next;
        if !is_wsdl_element(host, node)? {
            continue;
        }
        if node_is_equal(node, b"types") {
            // TODO: Only one "types" is allowed
            let mut trav2 = (*node).children;
            while !trav2.is_null() {
                if node_is_equal_ex(trav2, Some(b"schema"), Some(XSD_NAMESPACE.as_bytes())) {
                    load_schema(host, cx, trav2)?;
                } else {
                    no_other_element(host, trav2)?;
                }
                trav2 = (*trav2).next;
            }
            continue;
        }
        if node_is_equal(node, b"import") {
            // TODO: namespace ???
            let location = get_attribute((*node).properties, b"location");
            if !location.is_null() {
                let uri = schema_location_construct_uri(location).unwrap_or_default();
                rhp_values::stack::deep(|| load_wsdl_ex(host, &uri, cx, true))?;
            }
            continue;
        }
        let tables: [(&[u8], &RefCell<Table<Node>>); 4] = [
            (b"message", &cx.messages),
            (b"portType", &cx.port_types),
            (b"binding", &cx.bindings),
            (b"service", &cx.services),
        ];
        match tables.iter().find(|(what, _)| node_is_equal(node, what)) {
            Some((what, table)) => {
                let Some(name) = attr_text(get_attribute((*node).properties, b"name")) else {
                    return Err(error(host, &[b"<", what, b"> has no name attribute"]));
                };
                if !table.borrow_mut().add(name, node) {
                    return Err(error(
                        host,
                        &[b"<", what, b"> '", name, b"' already defined"],
                    ));
                }
            }
            None if !node_is_equal(node, b"documentation") => {
                return Err(unexpected(host, node));
            }
            None => {}
        }
    }
    Ok(())
}

/// The part of a QName after its last colon.
fn local_name(name: &[u8]) -> &[u8] {
    name.iter()
        .rposition(|&b| b == b':')
        .map_or(name, |p| &name[p + 1..])
}

unsafe fn find_message(host: &mut dyn Host, cx: &SdlCtx, name: &[u8]) -> R<Node> {
    let found = cx.messages.borrow().find(local_name(name));
    found.ok_or_else(|| error(host, &[b"Missing <message> with name '", name, b"'"]))
}

/// The `encodingStyle` of an element whose use is "encoded".
unsafe fn encoding_style(host: &mut dyn Host, node: Node) -> R<i32> {
    let a = get_attribute((*node).properties, b"encodingStyle");
    if a.is_null() {
        return Err(error(host, &[b"Unspecified encodingStyle"]));
    }
    let v = attr_content(a);
    if v == SOAP_1_1_ENC_NAMESPACE.as_bytes() {
        Ok(SOAP_ENCODING_1_1)
    } else if v == SOAP_1_2_ENC_NAMESPACE.as_bytes() {
        Ok(SOAP_ENCODING_1_2)
    } else {
        Err(error(host, &[b"Unknown encodingStyle '", v, b"'"]))
    }
}

unsafe fn str_attr(node: Node, name: &[u8]) -> Option<Str> {
    let a = get_attribute((*node).properties, name);
    (!a.is_null()).then(|| rcs(attr_content(a)))
}

unsafe fn attr_is(node: Node, name: &[u8], v: &[u8]) -> bool {
    let a = get_attribute((*node).properties, name);
    !a.is_null() && attr_content(a) == v
}

fn header_key(h: &FunctionHeader) -> Vec<u8> {
    let name = h.name.get().unwrap_or_else(|| rcs(b""));
    match h.ns.get() {
        Some(ns) => [ns.to_bytes(), b":", name.to_bytes()].concat(),
        None => name.to_bytes().to_vec(),
    }
}

unsafe fn soap_binding_header(
    host: &mut dyn Host,
    cx: &SdlCtx,
    header: Node,
    soap_ns: &[u8],
    fault: bool,
) -> R<Rc<FunctionHeader>> {
    let tmp = get_attribute((*header).properties, b"message");
    if tmp.is_null() {
        return Err(error(host, &[b"Missing message attribute for <header>"]));
    }
    let message = find_message(host, cx, attr_content(tmp))?;

    let tmp = get_attribute((*header).properties, b"part");
    if tmp.is_null() {
        return Err(error(host, &[b"Missing part attribute for <header>"]));
    }
    let part_name = attr_content(tmp);
    let part = get_node_with_attribute_ex(
        (*message).children,
        Some(b"part"),
        Some(WSDL_NAMESPACE.as_bytes()),
        b"name",
        part_name,
        None,
    );
    if part.is_null() {
        return Err(error(
            host,
            &[b"Missing part '", part_name, b"' in <message>"],
        ));
    }

    let h = FunctionHeader::default();
    h.name.set(Some(rcs(part_name)));
    h.use_.set(if attr_is(header, b"use", b"encoded") {
        SOAP_ENCODED
    } else {
        SOAP_LITERAL
    });
    h.ns.set(str_attr(header, b"namespace"));
    if h.use_.get() == SOAP_ENCODED {
        h.encoding_style.set(encoding_style(host, header)?);
    }

    let (encode, element) = part_type(cx, part);
    h.encode.set(encode);
    if let Some(e) = element {
        if h.ns.get().is_none() {
            h.ns.set(e.namens.get());
        }
        if let Some(name) = e.name.get() {
            h.name.set(Some(name));
        }
        h.element.set(Some(e));
    }
    if !fault {
        let mut trav = (*header).children;
        while !trav.is_null() {
            if node_is_equal_ex(trav, Some(b"headerfault"), Some(soap_ns)) {
                let hf = soap_binding_header(host, cx, trav, soap_ns, true)?;
                h.headerfaults
                    .borrow_mut()
                    .get_or_insert_with(Table::default)
                    .add(&header_key(&hf), hf);
            } else {
                no_other_element(host, trav)?;
            }
            trav = (*trav).next;
        }
    }
    Ok(Rc::new(h))
}

/// The encoder and element of a <part>.
unsafe fn part_type(cx: &SdlCtx, part: Node) -> (Option<EncodePtr>, Option<SdlTypePtr>) {
    let ty = get_attribute((*part).properties, b"type");
    if !ty.is_null() {
        return (
            get_encoder_from_prefix(Some(&cx.sdl), part, attr_content(ty)),
            None,
        );
    }
    let element = get_attribute((*part).properties, b"element");
    if element.is_null() {
        return (None, None);
    }
    let e = get_element(&cx.sdl, part, attr_content(element));
    (e.as_ref().and_then(|e| e.encode.get()), e)
}

type Params = Table<Rc<SdlParam>>;

unsafe fn soap_binding_body(
    host: &mut dyn Host,
    cx: &SdlCtx,
    node: Node,
    soap_ns: &[u8],
    binding: &FunctionBody,
    params: &RefCell<Option<Params>>,
) -> R<()> {
    let mut trav = (*node).children;
    while !trav.is_null() {
        if node_is_equal_ex(trav, Some(b"body"), Some(soap_ns)) {
            let body = trav;
            binding.use_.set(if attr_is(body, b"use", b"literal") {
                SOAP_LITERAL
            } else {
                SOAP_ENCODED
            });
            if let Some(ns) = str_attr(body, b"namespace") {
                binding.ns.set(Some(ns));
            }
            let parts = get_attribute((*body).properties, b"parts");
            if !parts.is_null() {
                // Delete all parts those are not in the "parts" attribute
                let mut old: Vec<Rc<SdlParam>> = params
                    .borrow()
                    .as_ref()
                    .map_or_else(Vec::new, |p| p.values().cloned().collect());
                let mut new = Params::default();
                for part in attr_content(parts)
                    .split(|&b| b == b' ')
                    .filter(|p| !p.is_empty())
                {
                    let at = old
                        .iter()
                        .position(|p| p.name.get().is_some_and(|n| n.to_bytes() == part));
                    match at {
                        Some(i) => new.push(old.remove(i)),
                        None => {
                            return Err(error(host, &[b"Missing part '", part, b"' in <message>"]));
                        }
                    }
                }
                *params.borrow_mut() = Some(new);
            }
            if binding.use_.get() == SOAP_ENCODED {
                binding.encoding_style.set(encoding_style(host, body)?);
            }
        } else if node_is_equal_ex(trav, Some(b"header"), Some(soap_ns)) {
            let h = soap_binding_header(host, cx, trav, soap_ns, false)?;
            binding
                .headers
                .borrow_mut()
                .get_or_insert_with(Table::default)
                .add(&header_key(&h), h);
        } else {
            no_other_element(host, trav)?;
        }
        trav = (*trav).next;
    }
    Ok(())
}

unsafe fn wsdl_message(host: &mut dyn Host, cx: &SdlCtx, name: &[u8]) -> R<Params> {
    let message = find_message(host, cx, name)?;
    let mut parameters = Params::default();
    let mut trav = (*message).children;
    while !trav.is_null() {
        let part = trav;
        trav = (*trav).next;
        let ns = (*part).ns;
        if !ns.is_null() && cstr((*ns).href) != WSDL_NAMESPACE.as_bytes() {
            let name = cs((*part).name);
            return Err(error(
                host,
                &[b"Unexpected extensibility element <", &name, b">"],
            ));
        }
        if node_is_equal(part, b"documentation") {
            continue;
        }
        if !node_is_equal(part, b"part") {
            return Err(unexpected(host, part));
        }
        let param = SdlParam::default();
        let name = get_attribute((*part).properties, b"name");
        if name.is_null() {
            let m = cs((*message).name);
            return Err(error(
                host,
                &[b"No name associated with <part> '", &m, b"'"],
            ));
        }
        param.name.set(Some(rcs(attr_content(name))));
        let (encode, element) = part_type(cx, part);
        param.encode.set(encode);
        param.element.set(element);
        parameters.push(Rc::new(param));
    }
    Ok(parameters)
}

fn load_wsdl(host: &mut dyn Host, this: &ObjectHandle, uri: &[u8]) -> R<SdlPtr> {
    let sdl = Sdl::default();
    sdl.source.set(Some(rcs(uri)));
    let headers_to_keep = match client_prop_of(host, this, "_keep_headers") {
        Some(Value::Int(n)) => n,
        _ => 0,
    };
    let cx = SdlCtx {
        sdl: Rc::new(sdl),
        docs: RefCell::default(),
        messages: RefCell::default(),
        bindings: RefCell::default(),
        port_types: RefCell::default(),
        services: RefCell::default(),
        attributes: RefCell::default(),
        attribute_groups: RefCell::default(),
        old_header: RefCell::default(),
        headers_to_keep,
    };
    unsafe {
        load_wsdl_ex(host, uri, &cx, false)?;
        schema_pass2(host, &cx)?;

        let services: Vec<Node> = cx.services.borrow().values().copied().collect();
        if services.is_empty() {
            return Err(error(host, &[b"Couldn't bind to service"]));
        }
        let n = services.len();
        for (i, service) in services.into_iter().enumerate() {
            load_service(host, &cx, service, i + 1 == n)?;
        }
    }
    if cx.sdl.bindings.borrow().is_empty() {
        return Err(error(
            host,
            &[b"Could not find any usable binding services in WSDL."],
        ));
    }
    Ok(cx.sdl.clone())
}

unsafe fn load_service(host: &mut dyn Host, cx: &SdlCtx, service: Node, last: bool) -> R<()> {
    let mut has_soap_port = false;
    let mut trav = (*service).children;
    while !trav.is_null() {
        let port = trav;
        trav = (*trav).next;
        if !is_wsdl_element(host, port)? || node_is_equal(port, b"documentation") {
            continue;
        }
        if !node_is_equal(port, b"port") {
            return Err(unexpected(host, port));
        }
        let binding_attr = get_attribute((*port).properties, b"binding");
        if binding_attr.is_null() {
            return Err(error(host, &[b"No binding associated with <port>"]));
        }

        // find address and figure out binding type
        let mut address: Node = std::ptr::null_mut();
        let mut soap_ns: &[u8] = b"";
        let mut binding_type = 0;
        let mut trav2 = (*port).children;
        while !trav2.is_null() {
            if node_is_equal(trav2, b"address") && !(*trav2).ns.is_null() {
                let href = cstr((*(*trav2).ns).href);
                let soap = [
                    WSDL_SOAP11_NAMESPACE,
                    WSDL_SOAP12_NAMESPACE,
                    RPC_SOAP12_NAMESPACE,
                ]
                .into_iter()
                .find(|ns| ns.as_bytes() == href);
                if let Some(ns) = soap {
                    address = trav2;
                    soap_ns = ns.as_bytes();
                    binding_type = BINDING_SOAP;
                } else if [WSDL_HTTP11_NAMESPACE, WSDL_HTTP12_NAMESPACE]
                    .iter()
                    .any(|ns| ns.as_bytes() == href)
                {
                    address = trav2;
                    binding_type = BINDING_HTTP;
                }
            }
            if trav2 != address {
                no_other_element(host, trav2)?;
            }
            trav2 = (*trav2).next;
        }
        if address.is_null() || binding_type == BINDING_HTTP {
            if has_soap_port || !trav.is_null() || !last {
                continue;
            }
            if address.is_null() {
                return Err(error(host, &[b"No address associated with <port>"]));
            }
        }
        has_soap_port = true;

        let Some(location) = str_attr(address, b"location") else {
            return Err(error(host, &[b"No location associated with <port>"]));
        };
        let tmpbinding = Rc::new(SdlBinding::default());
        tmpbinding.binding_type.set(binding_type);
        tmpbinding.location.set(Some(location));

        let ctype = local_name(attr_content(binding_attr));
        let found = cx.bindings.borrow().find(ctype);
        let Some(binding) = found else {
            return Err(error(
                host,
                &[b"No <binding> element with name '", ctype, b"'"],
            ));
        };

        if binding_type == BINDING_SOAP {
            let mut soap_binding = SoapBinding {
                style: SOAP_DOCUMENT,
                transport: 0,
            };
            let node = get_node_ex((*binding).children, b"binding", Some(soap_ns));
            if !node.is_null() {
                if attr_is(node, b"style", b"rpc") {
                    soap_binding.style = SOAP_RPC;
                }
                let transport = get_attribute((*node).properties, b"transport");
                if !transport.is_null() {
                    if attr_content(transport) != WSDL_HTTP_TRANSPORT.as_bytes() {
                        // try the next binding
                        continue;
                    }
                    soap_binding.transport = SOAP_TRANSPORT_HTTP;
                }
            }
            *tmpbinding.attributes.borrow_mut() = Some(soap_binding);
        }

        let Some(name) = str_attr(binding, b"name") else {
            return Err(error(host, &[b"Missing 'name' attribute for <binding>"]));
        };
        tmpbinding.name.set(Some(name.clone()));
        let ty = get_attribute((*binding).properties, b"type");
        if ty.is_null() {
            return Err(error(host, &[b"Missing 'type' attribute for <binding>"]));
        }
        let ty = attr_content(ty);
        // (the first colon here)
        let ctype = ty
            .iter()
            .position(|&b| b == b':')
            .map_or(ty, |p| &ty[p + 1..]);
        let found = cx.port_types.borrow().find(ctype);
        let Some(port_type) = found else {
            return Err(error(
                host,
                &[b"Missing <portType> with name '", name.to_bytes(), b"'"],
            ));
        };

        let mut trav2 = (*binding).children;
        while !trav2.is_null() {
            let operation = trav2;
            trav2 = (*trav2).next;
            if (binding_type == BINDING_SOAP
                && node_is_equal_ex(operation, Some(b"binding"), Some(soap_ns)))
                || !is_wsdl_element(host, operation)?
                || node_is_equal(operation, b"documentation")
            {
                continue;
            }
            if !node_is_equal(operation, b"operation") {
                return Err(unexpected(host, operation));
            }
            let f = load_operation(host, cx, operation, port_type, &tmpbinding, soap_ns)?;
            let name = f.function_name.get().unwrap_or_else(|| rcs(b""));
            let lc = name.to_bytes().to_ascii_lowercase();
            // (the request name is the function name: `requests` stays empty)
            let mut functions = cx.sdl.functions.borrow_mut();
            if !functions.add(&lc, f.clone()) {
                functions.push(f);
            }
        }

        let mut bindings = cx.sdl.bindings.borrow_mut();
        if !bindings.add(name.to_bytes(), tmpbinding.clone()) {
            bindings.push(tmpbinding);
        }
    }
    Ok(())
}

unsafe fn load_operation(
    host: &mut dyn Host,
    cx: &SdlCtx,
    operation: Node,
    port_type: Node,
    binding: &BindingPtr,
    soap_ns: &[u8],
) -> R<FunctionPtr> {
    let soap = binding.binding_type.get() == BINDING_SOAP;
    let wsdl = Some(WSDL_NAMESPACE.as_bytes());
    let Some(op_name) = str_attr(operation, b"name") else {
        return Err(error(host, &[b"Missing 'name' attribute for <operation>"]));
    };
    let op = op_name.to_bytes();

    let mut trav3 = (*operation).children;
    while !trav3.is_null() {
        if !(soap && node_is_equal_ex(trav3, Some(b"operation"), Some(soap_ns)))
            && is_wsdl_element(host, trav3)?
            && ![&b"input"[..], b"output", b"fault", b"documentation"]
                .iter()
                .any(|n| node_is_equal(trav3, n))
        {
            return Err(unexpected(host, trav3));
        }
        trav3 = (*trav3).next;
    }

    let pt_op = get_node_with_attribute_ex(
        (*port_type).children,
        Some(b"operation"),
        wsdl,
        b"name",
        op,
        None,
    );
    if pt_op.is_null() {
        return Err(error(
            host,
            &[b"Missing <portType>/<operation> with name '", op, b"'"],
        ));
    }

    let f = SdlFunction::default();
    f.function_name.set(Some(op_name.clone()));
    let mut fnb = None;
    if soap {
        let b = SoapBindingFunction::default();
        let style = binding
            .attributes
            .borrow()
            .map_or(SOAP_DOCUMENT, |b| b.style);
        b.style.set(style);
        let so = get_node_ex((*operation).children, b"operation", Some(soap_ns));
        if !so.is_null() {
            b.soap_action.set(str_attr(so, b"soapAction"));
            let a = get_attribute((*so).properties, b"style");
            if !a.is_null() {
                b.style.set(if attr_content(a) == b"rpc" {
                    SOAP_RPC
                } else {
                    SOAP_DOCUMENT
                });
            }
        }
        let b = Rc::new(b);
        f.binding_attributes.set(Some(b.clone()));
        fnb = Some(b);
    }

    for output in [false, true] {
        let what: &[u8] = if output { b"output" } else { b"input" };
        let node = get_node_ex((*pt_op).children, what, wsdl);
        if node.is_null() {
            continue;
        }
        let message = get_attribute((*node).properties, b"message");
        if message.is_null() {
            return Err(error(
                host,
                &[b"Missing name for <", what, b"> of '", op, b"'"],
            ));
        }
        let params = wsdl_message(host, cx, attr_content(message))?;
        let to = if output {
            f.response_name.set(Some(rcs(&[op, b"Response"].concat())));
            &f.response_parameters
        } else {
            f.request_name.set(Some(op_name.clone()));
            &f.request_parameters
        };
        *to.borrow_mut() = Some(params);
        if let Some(b) = &fnb {
            let node = get_node_ex((*operation).children, what, wsdl);
            if !node.is_null() {
                let body = if output { &b.output } else { &b.input };
                soap_binding_body(host, cx, node, soap_ns, body, to)?;
            }
        }
    }

    let mut fault = (*pt_op).children;
    while !fault.is_null() {
        let node = fault;
        fault = (*fault).next;
        if !node_is_equal_ex(node, Some(b"fault"), wsdl) {
            continue;
        }
        let Some(name) = str_attr(node, b"name") else {
            return Err(error(host, &[b"Missing name for <fault> of '", op, b"'"]));
        };
        let message = get_attribute((*node).properties, b"message");
        if message.is_null() {
            return Err(error(host, &[b"Missing name for <output> of '", op, b"'"]));
        }
        let details = wsdl_message(host, cx, attr_content(message))?;
        if details.len() > 1 {
            return Err(error(
                host,
                &[
                    b"The fault message '",
                    attr_content(message),
                    b"' must have a single part",
                ],
            ));
        }
        let fl = SdlFault::default();
        fl.name.set(Some(name.clone()));
        *fl.details.borrow_mut() = Some(details);
        if soap {
            let sf = get_node_with_attribute_ex(
                (*operation).children,
                Some(b"fault"),
                wsdl,
                b"name",
                name.to_bytes(),
                None,
            );
            let mut n = if sf.is_null() { sf } else { (*sf).children };
            while !n.is_null() {
                if node_is_equal_ex(n, Some(b"fault"), Some(soap_ns)) {
                    let mut b = FunctionFault {
                        use_: if attr_is(n, b"use", b"encoded") {
                            SOAP_ENCODED
                        } else {
                            SOAP_LITERAL
                        },
                        ns: str_attr(n, b"namespace"),
                        encoding_style: 0,
                    };
                    if b.use_ == SOAP_ENCODED {
                        b.encoding_style = encoding_style(host, n)?;
                    }
                    fl.binding_attributes.set(Some(b));
                } else {
                    no_other_element(host, n)?;
                }
                n = (*n).next;
            }
        }
        let added = f
            .faults
            .borrow_mut()
            .get_or_insert_with(Table::default)
            .add(name.to_bytes(), Rc::new(fl));
        if !added {
            return Err(error(
                host,
                &[
                    b"<fault> with name '",
                    name.to_bytes(),
                    b"' already defined in '",
                    op,
                    b"'",
                ],
            ));
        }
    }
    f.binding.set(Some(binding.clone()));
    Ok(Rc::new(f))
}

/// php_stream_context_get_option
pub(crate) fn context_option(
    host: &dyn Host,
    context: &Value,
    wrapper: &[u8],
    option: &[u8],
) -> Option<Value> {
    let key = |k: &[u8]| rhp_values::ArrayKey::from_bytes(k);
    let Value::Array(all) = host.stream_context_options(context) else {
        return None;
    };
    let Some(Value::Array(w)) = all.get(&key(wrapper)).map(crate::deref) else {
        return None;
    };
    w.get(&key(option)).map(crate::deref)
}

/// The document's description, read or from a cache.
pub(crate) fn get_sdl(
    host: &mut dyn Host,
    this: &ObjectHandle,
    uri: &[u8],
    mut cache_wsdl: i64,
) -> R<SdlPtr> {
    let mut uri = z(uri).into_bytes();
    if !uri.contains(&b':') && !uri.starts_with(b"/") {
        // (VCWD_REALPATH() of an empty path is the current directory)
        let path = if uri.is_empty() { &b"."[..] } else { &uri };
        match crate::zend::virtual_cwd::realpath_strict(path) {
            Some(full) => uri = full,
            None => cache_wsdl = WSDL_CACHE_NONE,
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let ttl = ini_long(host, b"soap.wsdl_cache_ttl");

    if cache_wsdl & WSDL_CACHE_MEMORY != 0 {
        if let Some(sdl) = sdl_cache::memory_find(&uri, now.wrapping_sub(ttl)) {
            return Ok(sdl);
        }
    }
    let mut file = None;
    if cache_wsdl & WSDL_CACHE_DISK != 0 && uri.len() < libc::PATH_MAX as usize {
        let name = sdl_cache::file_name(host, &uri)?;
        if let Some((sdl, t)) = sdl_cache::get_sdl_from_cache(&name, &uri, now.wrapping_sub(ttl)) {
            if cache_wsdl & WSDL_CACHE_MEMORY != 0 {
                sdl_cache::memory_add(host, &uri, t, &sdl);
            }
            return Ok(sdl);
        }
        file = Some(name);
    }

    let context = wsdl_context(host, this, &uri)?;
    let old_context = crate::ext::libxml::swap_stream_context(Some(context));
    let old_code = with(|g| g.error_code.replace(Some("WSDL")));
    let sdl = load_wsdl(host, this, &uri);
    with(|g| g.error_code.set(old_code));
    crate::ext::libxml::swap_stream_context(old_context);
    let sdl = sdl?;

    if let Some(name) = file {
        sdl_cache::add_sdl_to_cache(host, &name, &uri, now, &sdl);
    }
    if cache_wsdl & WSDL_CACHE_MEMORY != 0 {
        sdl_cache::memory_add(host, &uri, now, &sdl);
    }
    Ok(sdl)
}

/// The stream context the documents are loaded with.
fn wsdl_context(host: &mut dyn Host, this: &ObjectHandle, uri: &[u8]) -> R<Value> {
    let mut context = None;
    let mut headers = Vec::new();
    let mut has_proxy_authorization = false;
    let mut has_authorization = false;
    let new = |host: &mut dyn Host| host.create_stream_context(Value::Array(PhpArray::new()));
    if is_a(host, this, "SoapClient") {
        let c = client_prop(this, "_stream_context");
        if matches!(c, Value::Resource(_)) {
            context = Some(c);
        }
        if let Value::Str(ua) = client_prop(this, "_user_agent") {
            if !ua.as_bytes().is_empty() {
                headers.extend_from_slice(b"User-Agent: ");
                headers.extend_from_slice(ua.as_bytes());
                headers.extend_from_slice(b"\r\n");
            }
        }
        if let (Value::Str(h), Value::Int(p)) = (
            client_prop(this, "_proxy_host"),
            client_prop(this, "_proxy_port"),
        ) {
            let proxy = [b"tcp://", h.as_bytes(), format!(":{p}").as_bytes()].concat();
            let c = context.get_or_insert_with(|| new(host)).clone();
            host.stream_context_set_option(&c, b"http", b"proxy", Value::str(proxy));
            if uri.len() < 8 || !uri[..8].eq_ignore_ascii_case(b"https://") {
                let v = Value::Bool(true);
                host.stream_context_set_option(&c, b"http", b"request_fulluri", v);
            }
            has_proxy_authorization = http::proxy_authentication(this, &mut headers);
        }
        has_authorization = http::basic_authentication(this, &mut headers);
    }
    let context = match context {
        Some(c) => c,
        None => new(host),
    };

    // Use HTTP/1.1 with "Connection: close" by default
    if context_option(host, &context, b"http", b"protocol_version").is_none() {
        host.stream_context_set_option(&context, b"http", b"protocol_version", Value::Float(1.1));
        headers.extend_from_slice(b"Connection: close\r\n");
    }
    if !headers.is_empty() {
        http::http_context_headers(
            host,
            Some(&context),
            has_authorization,
            has_proxy_authorization,
            false,
            &mut headers,
        );
        host.stream_context_set_option(&context, b"http", b"header", Value::str(headers));
    }
    Ok(context)
}
