//! DOMXPath over libxml2's XPath engine, ported from php-src
//! ext/dom/xpath.c. The PHP functions it can call are in
//! [`super::xpath_callbacks`].

use std::cell::RefCell;
use std::ffi::c_int;
use std::ptr;
use std::rc::Rc;

use rhp_values::{ObjectHandle, Value};

use super::util::*;
use super::xpath_callbacks::{clean_argument_stack, Callbacks, NodesetMode};
use super::{
    arg, bytes, class_of, create_object, ensure_intern, get_obj, intern_of, lists, throw, xs, Cx,
    DomObject, Kind, INVALID_STATE_ERR,
};
use crate::ext::libxml::ffi;
use crate::ext::libxml::node as lxn;
use crate::ext::libxml::sys::{self, XmlNode};
use crate::Thrown;

/// The DOMXPath part of `dom_xpath_object`.
pub struct XPathState {
    pub ctx: *mut sys::xmlXPathContext,
    pub register_node_ns: bool,
    pub evaluation_depth: u32,
    /// Shared: a callback may register more while an evaluation runs.
    pub callbacks: Rc<Callbacks>,
}

impl XPathState {
    pub fn new() -> Self {
        XPathState {
            ctx: ptr::null_mut(),
            register_node_ns: true,
            evaluation_depth: 0,
            callbacks: Rc::default(),
        }
    }

    /// dom_xpath_objects_free_storage's context part.
    pub fn free_context(&mut self) {
        if !self.ctx.is_null() {
            unsafe { sys::xmlXPathFreeContext(self.ctx) };
            self.ctx = ptr::null_mut();
        }
        self.callbacks.clear();
    }
}

impl Default for XPathState {
    fn default() -> Self {
        XPathState::new()
    }
}

/// php_dom_xpath_callbacks_get_gc_for_whole_object
pub fn get_gc(h: &ObjectHandle, out: &mut Vec<Value>) {
    let Some(d) = crate::zend::object_handlers::payload_of::<DomObject>(h) else {
        return;
    };
    let Kind::XPath(st) = &d.kind else { return };
    let Ok(st) = st.try_borrow() else { return };
    st.callbacks.get_gc(out);
}

fn state(d: &DomObject) -> &RefCell<XPathState> {
    match &d.kind {
        Kind::XPath(x) => x,
        _ => unreachable!("not a DOMXPath"),
    }
}

fn callbacks(d: &DomObject) -> Rc<Callbacks> {
    state(d).borrow().callbacks.clone()
}

fn this_xpath(this: &Value) -> Rc<DomObject> {
    ensure_intern(this, || Kind::XPath(RefCell::new(XPathState::new()))).expect("a DOMXPath")
}

pub fn construct(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let docv = arg(args, 0);
    let register_node_ns = super::boolean(args, 1);
    let intern = this_xpath(this);
    if state(&intern).borrow().evaluation_depth > 0 {
        return Err(Thrown::error(
            "Error",
            format!(
                "Cannot call {}::__construct() while an XPath evaluation is in progress",
                class_of(cx.host, this)
            ),
        ));
    }
    let (docobj, docn) = get_obj(cx, &docv)?;
    let ctx = unsafe { sys::xmlXPathNewContext(docn.cast()) };
    if ctx.is_null() {
        throw(cx, INVALID_STATE_ERR, true)?;
    }
    {
        let mut st = state(&intern).borrow_mut();
        if !st.ctx.is_null() {
            lxn::decrement_doc_ref(&intern.base);
            st.free_context();
        }
        unsafe {
            sys::xmlXPathRegisterFuncNS(
                ctx,
                c"functionString".as_ptr().cast(),
                c"http://php.net/xpath".as_ptr().cast(),
                Some(ext_function_string_php),
            );
            sys::xmlXPathRegisterFuncNS(
                ctx,
                c"function".as_ptr().cast(),
                c"http://php.net/xpath".as_ptr().cast(),
                Some(ext_function_object_php),
            );
            sys::rhp_xml_xpath_set_user_data(ctx, Rc::as_ptr(&intern) as *mut _);
        }
        st.ctx = ctx;
        st.register_node_ns = register_node_ns;
    }
    intern.base.document.set(docobj.document());
    lxn::increment_doc_ref(&intern.base, docn.cast());
    Ok(Value::Null)
}

pub fn register_namespace(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let prefix = c(&bytes(args, 0));
    let uri = c(&bytes(args, 1));
    let intern = this_xpath(this);
    let ctx = state(&intern).borrow().ctx;
    if ctx.is_null() {
        return Err(Thrown::error("Error", "Invalid XPath Context"));
    }
    let _ = cx;
    Ok(Value::Bool(
        unsafe { sys::xmlXPathRegisterNs(ctx, prefix.as_ptr(), uri.as_ptr()) } == 0,
    ))
}

/// dom_xpath_intern_for_doc: the object whose document a found node gets
/// (a callback may return nodes of another document).
fn intern_for_doc(xpath: &Rc<DomObject>, doc: *mut sys::XmlDoc) -> Rc<DomObject> {
    let ptr_of = |d: &DomObject| unsafe { d.document().as_ref().map(|r| r.ptr) };
    if ptr_of(xpath) == Some(doc) {
        return xpath.clone();
    }
    fn search(v: &Value, doc: *mut sys::XmlDoc) -> Option<Rc<DomObject>> {
        match v {
            Value::Object(_) => {
                let d = intern_of(v)?;
                (unsafe { d.document().as_ref() }.map(|r| r.ptr) == Some(doc)).then_some(d)
            }
            Value::Array(a) => a.iter().find_map(|(_, x)| search(x, doc)),
            _ => None,
        }
    }
    let callbacks = callbacks(xpath);
    let list = callbacks.node_list.borrow();
    list.iter()
        .find_map(|v| search(v, doc))
        .unwrap_or_else(|| xpath.clone())
}

/// A DOMNameSpaceNode for a namespace node of an XPath result, whose
/// parent element libxml2 keeps in the copy's `next`.
fn namespace_result(cx: &mut Cx, node: *mut XmlNode, domobj: &DomObject) -> Result<Value, Thrown> {
    let original = node as *mut sys::XmlNs;
    let nsparent = unsafe { (*original).next } as *mut XmlNode;
    let parent = create_object(cx, nsparent, Some(domobj))?;
    let parent_intern = intern_of(&parent).expect("a node object");
    super::node::create_fake_namespace_decl(cx, nsparent, original, &parent_intern)
}

fn eval(cx: &mut Cx, this: &Value, args: &[Value], query: bool) -> Result<Value, Thrown> {
    let expr = bytes(args, 0);
    let context = arg(args, 1);
    let intern = this_xpath(this);
    let modern = class_of(cx.host, this) == "Dom\\XPath";
    let register_node_ns = if args.len() >= 3 {
        super::boolean(args, 2)
    } else {
        state(&intern).borrow().register_node_ns
    };
    let ctxp = state(&intern).borrow().ctx;
    if ctxp.is_null() {
        return Err(Thrown::error("Error", "Invalid XPath Context"));
    }
    let docp = unsafe { sys::rhp_xml_xpath_doc(ctxp) };
    if docp.is_null() {
        if modern {
            return Err(Thrown::error("Error", "Invalid XPath Document Pointer"));
        }
        cx.warn("Invalid XPath Document Pointer")?;
        return Ok(Value::Bool(false));
    }
    let mut nodep: *mut XmlNode = ptr::null_mut();
    if !matches!(context, Value::Null) {
        nodep = get_obj(cx, &context)?.1;
    }
    if nodep.is_null() {
        nodep = unsafe { sys::xmlDocGetRootElement(docp) };
    }
    if !nodep.is_null() && unsafe { (*nodep).doc } != docp {
        return Err(Thrown::error("Error", "Node from wrong document"));
    }
    let ce = c(&expr);
    let xpathobjp = unsafe {
        let old_node = sys::rhp_xml_xpath_node(ctxp);
        let mut old_nr = 0;
        let old_ns = sys::rhp_xml_xpath_namespaces(ctxp, &mut old_nr);
        sys::rhp_xml_xpath_set_node(ctxp, nodep);
        let mut list: *mut *mut sys::XmlNs = ptr::null_mut();
        let mut modern_list: Vec<*mut sys::XmlNs> = Vec::new();
        if register_node_ns && !nodep.is_null() && modern {
            modern_list =
                super::nscompat::in_scope_ns(super::modern::mapper(&intern), nodep, false);
            sys::rhp_xml_xpath_set_namespaces(
                ctxp,
                modern_list.as_mut_ptr(),
                modern_list.len() as c_int,
            );
        } else if register_node_ns && !nodep.is_null() {
            list = sys::xmlGetNsList((*nodep).doc, nodep);
            let mut count = 0;
            if !list.is_null() {
                while !(*list.add(count)).is_null() {
                    count += 1;
                }
            }
            sys::rhp_xml_xpath_set_namespaces(ctxp, list, count as c_int);
        }
        state(&intern).borrow_mut().evaluation_depth += 1;
        let r = cx.with_libxml_owned(
            || sys::xmlXPathEvalExpression(ce.as_ptr(), ctxp),
            |o| {
                if !o.is_null() {
                    sys::xmlXPathFreeObject(o)
                }
            },
        );
        state(&intern).borrow_mut().evaluation_depth -= 1;
        sys::rhp_xml_xpath_set_node(ctxp, old_node);
        sys::rhp_xml_xpath_set_namespaces(ctxp, old_ns, old_nr);
        if !list.is_null() {
            sys::xml_free(list);
        }
        drop(modern_list);
        match r {
            Ok(o) => o,
            Err(t) => {
                // An exception from a callback: php returns its result
                // (if any) with the exception pending; the exception wins.
                return Err(t);
            }
        }
    };
    if xpathobjp.is_null() {
        if modern {
            return Err(Thrown::error(
                "Error",
                "Could not evaluate XPath expression",
            ));
        }
        return Ok(Value::Bool(false));
    }
    let result = (|| -> Result<Value, Thrown> {
        unsafe {
            let t = (*xpathobjp).type_;
            if query || t == sys::XPATH_NODESET {
                let mut nodes = Vec::new();
                let set = (*xpathobjp).nodesetval;
                if t == sys::XPATH_NODESET && !set.is_null() && (*set).nodeNr > 0 {
                    for i in 0..(*set).nodeNr as usize {
                        let node = *(*set).nodeTab.add(i);
                        let child = if (*node).type_ == sys::XML_NAMESPACE_DECL {
                            if modern {
                                super::throw_msg(
                                    cx,
                                    super::NOT_SUPPORTED_ERR,
                                    "The namespace axis is not well-defined in the living DOM specification. Use Dom\\Element::getInScopeNamespaces() or Dom\\Element::getDescendantNamespaces() instead.",
                                    true,
                                )?;
                            }
                            let nsparent = (*(node as *mut sys::XmlNs)).next as *mut XmlNode;
                            let parent = intern_for_doc(&intern, (*nsparent).doc);
                            namespace_result(cx, node, &parent)?
                        } else {
                            let parent = intern_for_doc(&intern, (*node).doc);
                            create_object(cx, node, Some(&parent))?
                        };
                        nodes.push(child);
                    }
                }
                let class: &[u8] = if modern {
                    b"Dom\\NodeList"
                } else {
                    b"DOMNodeList"
                };
                return lists::nodeset_list(cx, class, nodes);
            }
            Ok(match t {
                sys::XPATH_BOOLEAN => Value::Bool((*xpathobjp).boolval != 0),
                sys::XPATH_NUMBER => Value::Float((*xpathobjp).floatval),
                sys::XPATH_STRING => xs((*xpathobjp).stringval),
                _ => Value::Null,
            })
        }
    })();
    unsafe { sys::xmlXPathFreeObject(xpathobjp) };
    result
}

pub fn query(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    eval(cx, this, args, true)
}

pub fn evaluate(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    eval(cx, this, args, false)
}

pub fn register_php_functions(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let intern = this_xpath(this);
    callbacks(&intern).update_method_handler(cx, arg(args, 0), "restrict")?;
    Ok(Value::Null)
}

pub fn register_php_function_ns(
    cx: &mut Cx,
    this: &Value,
    args: &[Value],
) -> Result<Value, Thrown> {
    let intern = this_xpath(this);
    let (ns, name) =
        callbacks(&intern).update_single_method_handler(cx, args, "http://php.net/xpath")?;
    let ctx = state(&intern).borrow().ctx;
    if !ctx.is_null() {
        let cn = c(&name);
        let cns = c(&ns);
        unsafe {
            sys::xmlXPathRegisterFuncNS(
                ctx,
                cn.as_ptr(),
                cns.as_ptr(),
                Some(ext_function_trampoline),
            )
        };
    }
    Ok(Value::Null)
}

pub fn quote(cx: &mut Cx, _: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let input = bytes(args, 0);
    if input.contains(&0) {
        return Err(crate::zend::zpp::value_error(
            &cx.fname,
            1,
            "str",
            "must not contain any null bytes",
        ));
    }
    if !rhp_values::mem::reserve_str(input.len() + 2) {
        return Ok(Value::str(""));
    }
    if !input.contains(&b'\'') {
        return Ok(Value::str([&b"'"[..], &input, b"'"].concat()));
    }
    if !input.contains(&b'"') {
        return Ok(Value::str([&b"\""[..], &input, b"\""].concat()));
    }
    let mut out = b"concat(".to_vec();
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        let ds = rest.iter().position(|&b| b == b'\'').unwrap_or(rest.len());
        let dd = rest.iter().position(|&b| b == b'"').unwrap_or(rest.len());
        let n = ds.max(dd);
        let q = if ds > dd { b'\'' } else { b'"' };
        out.push(q);
        out.extend_from_slice(&rest[..n]);
        out.push(q);
        out.push(b',');
        i += n;
    }
    let last = out.len() - 1;
    out[last] = b')';
    Ok(Value::str(out))
}

// ---- the callbacks libxml2 calls ----

/// The DOMXPath object of a parser context (dom_xpath_ext_fetch_intern).
fn fetch_intern(ctxt: *mut sys::xmlXPathParserContext) -> Option<Rc<DomObject>> {
    unsafe {
        let ctx = sys::rhp_xml_xpath_parser_context(ctxt);
        let p = sys::rhp_xml_xpath_user_data(ctx) as *const DomObject;
        if p.is_null() {
            sys::rhp_xml_generic_error_msg(
                c"xmlExtFunctionTest: failed to get the internal object\n".as_ptr(),
            );
            return None;
        }
        // The evaluating builtin holds a reference to the payload.
        Rc::increment_strong_count(p);
        Some(Rc::from_raw(p))
    }
}

/// Run one PHP function call for the DOMXPath object of `ctxt`.
fn call_function(
    ctxt: *mut sys::xmlXPathParserContext,
    nargs: c_int,
    mode: NodesetMode,
    custom: bool,
) {
    ffi::guard((), || {
        let Some(intern) = fetch_intern(ctxt) else {
            clean_argument_stack(ctxt, nargs);
            return;
        };
        let callbacks = callbacks(&intern);
        // dom_xpath_proxy_factory
        let factory = |cx: &mut Cx, node: *mut XmlNode| {
            let parent = intern_for_doc(&intern, unsafe { (*node).doc });
            create_object(cx, node, Some(&parent))
        };
        if custom {
            callbacks.call_custom_ns(ctxt, nargs, mode, &factory);
        } else {
            callbacks.call_php_ns(ctxt, nargs, mode, &factory);
        }
    })
}

unsafe extern "C" fn ext_function_string_php(ctxt: *mut sys::xmlXPathParserContext, nargs: c_int) {
    call_function(ctxt, nargs, NodesetMode::ToString, false);
}

unsafe extern "C" fn ext_function_object_php(ctxt: *mut sys::xmlXPathParserContext, nargs: c_int) {
    call_function(ctxt, nargs, NodesetMode::ToNodeset, false);
}

unsafe extern "C" fn ext_function_trampoline(ctxt: *mut sys::xmlXPathParserContext, nargs: c_int) {
    call_function(ctxt, nargs, NodesetMode::ToNodeset, true);
}
