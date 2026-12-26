//! ext/soap/php_packet_soap.c: the response a client got.

use rhp_values::{ArrayKey, ObjectHandle, PhpArray, Value};

use super::encoding::{master_to_zval, IS_STRING, R};
use super::serialize::{children, elements, lexists, only_child};
use super::types::*;
use super::xml::*;
use super::*;
use crate::ext::libxml::sys::*;
use crate::Host;

/// parse_packet_soap: `false` when a fault was set.
pub(super) unsafe fn parse_packet_soap(
    host: &mut dyn Host,
    this: &ObjectHandle,
    buffer: &[u8],
    function: Option<&FunctionPtr>,
    ret: &mut Value,
    soap_headers: Option<&mut PhpArray>,
) -> R<bool> {
    // Response for one-way operation
    if buffer.is_empty() {
        return Ok(true);
    }
    let client = |host: &mut dyn Host, msg: &str| -> R<bool> {
        add_soap_fault(host, this, Some("Client"), Some(msg.as_bytes()))?;
        Ok(false)
    };
    let Some(response) = soap_xml_parse_memory(host, buffer)? else {
        return client(host, "looks like we got no XML document");
    };
    if !xmlGetIntSubset(response.0).is_null() {
        return client(host, "DTD are not supported by SOAP");
    }

    // Get <Envelope> element
    let mut env: Node = std::ptr::null_mut();
    let mut version = SOAP_1_1;
    let mut envelope_ns = SOAP_1_1_ENV_NAMESPACE;
    for node in elements((*response.0).children) {
        let is = |ns: &str| node_is_equal_ex(node, Some(b"Envelope"), Some(ns.as_bytes()));
        if env.is_null() && is(SOAP_1_1_ENV_NAMESPACE) {
            env = node;
        } else if env.is_null() && is(SOAP_1_2_ENV_NAMESPACE) {
            env = node;
            version = SOAP_1_2;
            envelope_ns = SOAP_1_2_ENV_NAMESPACE;
        } else {
            let msg = Some(&b"Wrong Version"[..]);
            add_soap_fault(host, this, Some("VersionMismatch"), msg)?;
            return Ok(false);
        }
    }
    if env.is_null() {
        return client(host, "looks like we got XML without \"Envelope\" element");
    }
    if let Some(msg) = bad_attributes(env, "Envelope", version, true) {
        return client(host, &msg);
    }
    let parts = Parts::of(env, envelope_ns);
    if parts.body.is_null() {
        return client(host, "Body must be present in a SOAP envelope");
    }
    if let Some(msg) = bad_attributes(parts.body, "Body", version, version == SOAP_1_2) {
        return client(host, &msg);
    }
    if !parts.rest.is_null() && version == SOAP_1_2 {
        return client(host, "A SOAP 1.2 envelope can contain only Header and Body");
    }
    if !parts.head.is_null() {
        if let Some(msg) = bad_attributes(parts.head, "Header", version, true) {
            return client(host, &msg);
        }
    }

    // Check if <Body> contains <Fault> element
    let body = (*parts.body).children;
    let fault = get_node_ex(body, b"Fault", Some(envelope_ns.as_bytes()));
    if !fault.is_null() {
        read_fault(host, this, fault, version)?;
        return Ok(false);
    }

    // Parse content of <Body> element
    let mut out = PhpArray::new();
    let mut count = 0;
    let mut hdrs = None;
    if let Some(resp) = elements(body).next() {
        let fnb = function
            .filter(|f| f.is_soap())
            .and_then(|f| Some((f, f.binding_attributes.get()?)));
        if let Some((f, fnb)) = fnb {
            // Function has WSDL description
            let params = f.params(true);
            let mut val: Node = std::ptr::null_mut();
            for param in &params {
                let mut ns = None;
                let name = if fnb.style.get() == SOAP_DOCUMENT {
                    match param.element.get() {
                        Some(e) => {
                            ns = e.namens.get();
                            e.name.get()
                        }
                        None => param.name.get(),
                    }
                } else {
                    f.response_name.get()
                };
                let name = name.unwrap_or_else(|| rcs(b""));
                let name = name.to_bytes();
                // Get value of parameter
                let ns = ns.as_deref().map(|n| n.to_bytes());
                let mut cur = get_node_ex(resp, name, ns);
                if cur.is_null() {
                    cur = get_node(resp, name);
                }
                if cur.is_null() && fnb.style.get() == SOAP_RPC {
                    cur = resp;
                }
                let pname = param.name.get().unwrap_or_else(|| rcs(b""));
                if !cur.is_null() {
                    if fnb.style.get() == SOAP_DOCUMENT {
                        val = cur;
                    } else {
                        let kids = (*cur).children;
                        val = get_node(kids, pname.to_bytes());
                        if params.len() == 1 {
                            for other in [&b"return"[..], b"result"] {
                                if val.is_null() {
                                    val = get_node(kids, other);
                                }
                            }
                            if val.is_null() {
                                val = only_child(cur);
                            }
                        }
                    }
                }
                let v = if val.is_null() {
                    // TODO: may be "nil" is not OK?
                    Value::Null
                } else {
                    // Decoding value of parameter
                    master_to_zval(host, param.encode.get().as_ref(), val)?
                };
                out.insert(ArrayKey::from_bytes(pname.to_bytes()), v);
                count += 1;
            }
            hdrs = Some(fnb);
        } else {
            // Function has no WSDL description
            for val in elements((*resp).children) {
                if node_is_equal_ex(val, Some(b"result"), Some(RPC_SOAP12_NAMESPACE.as_bytes())) {
                    continue;
                }
                let v = master_to_zval(host, None, val)?;
                let name = cs((*val).name);
                let key = ArrayKey::from_bytes(&name);
                if let Some(Value::Array(a)) = out.get_mut(&key) {
                    a.push(v);
                } else if lexists((*val).next, &name) {
                    let mut a = PhpArray::new();
                    a.push(v);
                    out.insert(key, Value::Array(a));
                } else {
                    out.insert(key, v);
                }
                count += 1;
            }
        }
    }
    *ret = match count {
        0 => Value::Null,
        1 => out.values().next().cloned().unwrap_or(Value::Null),
        _ => Value::Array(out),
    };

    if let (Some(soap_headers), false) = (soap_headers, parts.head.is_null()) {
        for node in elements((*parts.head).children) {
            let name = cs((*node).name);
            let enc = hdrs.as_ref().and_then(|fnb| {
                let headers = fnb.output.headers.borrow();
                let ns = (*node).ns;
                let key = if ns.is_null() {
                    name.clone()
                } else {
                    [cstr((*ns).href), b":", &name].concat()
                };
                headers.as_ref()?.find(&key)?.encode.get()
            });
            let v = master_to_zval(host, enc.as_ref(), node)?;
            soap_headers.insert(ArrayKey::from_bytes(&name), v);
        }
    }
    Ok(true)
}

/// The parts of an envelope.
pub(super) struct Parts {
    pub(super) head: Node,
    pub(super) body: Node,
    /// The element after the body.
    pub(super) rest: Node,
}

impl Parts {
    pub(super) unsafe fn of(env: Node, envelope_ns: &str) -> Parts {
        let ns = Some(envelope_ns.as_bytes());
        let mut all = elements((*env).children);
        let mut cur = all.next();
        let mut take = |name: &[u8], cur: &mut Option<Node>| match *cur {
            Some(n) if node_is_equal_ex(n, Some(name), ns) => {
                *cur = all.next();
                n
            }
            _ => std::ptr::null_mut(),
        };
        let head = take(b"Header", &mut cur);
        let body = take(b"Body", &mut cur);
        Parts {
            head,
            body,
            rest: cur.unwrap_or(std::ptr::null_mut()),
        }
    }
}

/// What is wrong with the attributes of an Envelope, Body or Header.
pub(super) unsafe fn bad_attributes(
    node: Node,
    what: &str,
    version: i32,
    qualified: bool,
) -> Option<String> {
    let mut attr = (*node).properties;
    while !attr.is_null() {
        if (*attr).ns.is_null() {
            if qualified {
                return Some(format!(
                    "A SOAP {what} element cannot have non Namespace qualified attributes"
                ));
            }
        } else if attr_is_equal_ex(
            attr,
            b"encodingStyle",
            Some(SOAP_1_2_ENV_NAMESPACE.as_bytes()),
        ) {
            if version == SOAP_1_2 {
                return Some(format!("encodingStyle cannot be specified on the {what}"));
            }
            if attr_content(attr) != SOAP_1_1_ENC_NAMESPACE.as_bytes() {
                return Some("Unknown data encoding style".into());
            }
        }
        attr = (*attr).next;
    }
    None
}

/// The response's <Fault> becomes the client's.
unsafe fn read_fault(host: &mut dyn Host, this: &ObjectHandle, fault: Node, version: i32) -> R<()> {
    let string = encoding::get_conversion(host, IS_STRING)?;
    let read = |host: &mut dyn Host, node: Node| -> R<Option<Vec<u8>>> {
        if children(node).is_null() {
            return Ok(None);
        }
        let v = master_to_zval(host, Some(&string), node)?;
        crate::zend::zpp::zval_get_string(host, &v).map(Some)
    };
    let kids = (*fault).children;
    let (code, reason, actor, detail);
    let mut lang = Vec::new();
    if version == SOAP_1_1 {
        let node = get_node(kids, b"faultcode");
        code = child_text(node);
        let node = get_node(kids, b"faultstring");
        reason = read(host, node)?;
        let node = get_node(kids, b"faultactor");
        actor = read(host, node)?;
        detail = get_node(kids, b"detail");
    } else {
        let node = get_node(kids, b"Code");
        code = child_text(get_node(children(node), b"Value"));
        let node = get_node(kids, b"Reason");
        let node = get_node(children(node), b"Text");
        reason = read(host, node)?;
        actor = None;
        if reason.is_some() {
            // xml:lang is required by SOAP 1.2, but for BC reasons we allow it to be missing
            let ns = Some(XML_NAMESPACE.as_bytes());
            let attr = get_attribute_ex((*node).properties, b"lang", ns);
            lang = attr_text(attr).unwrap_or(b"").to_vec();
        }
        detail = get_node(kids, b"Detail");
    }
    let detail = if detail.is_null() {
        None
    } else {
        Some(master_to_zval(host, None, detail)?)
    };
    let fault = new_soap_fault(
        host,
        code.as_deref(),
        reason.as_deref(),
        actor.as_deref(),
        detail,
        None,
        &lang,
    )?;
    store_soap_fault(host, this, fault);
    Ok(())
}

/// `node->children->content`
unsafe fn child_text(node: Node) -> Option<Vec<u8>> {
    if children(node).is_null() {
        return None;
    }
    child_content(node).map(<[u8]>::to_vec)
}
