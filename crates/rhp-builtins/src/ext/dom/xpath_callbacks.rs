//! The PHP functions an XPath expression can call (`php:function`,
//! `php:functionString`, registerPhpFunctionNS), for DOMXPath and
//! XSLTProcessor, ported from php-src ext/dom/xpath_callbacks.c. A callback
//! reaches PHP through the libxml FFI layer: what it throws is rethrown once
//! the evaluation returns.

use std::cell::RefCell;
use std::ffi::c_int;
use std::ptr;

use rhp_values::{ArrayKey, PhpArray, Value};

use super::util::*;
use super::{intern_of, nscompat, xs, Cx};
use crate::ext::libxml::ffi;
use crate::ext::libxml::sys::{self, XmlNode, XmlXPathObject};
use crate::Thrown;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    None,
    All,
    Set,
}

/// php_dom_xpath_callback_ns
struct CallbackNs {
    functions: Vec<(Vec<u8>, Value)>,
    mode: Mode,
}

impl CallbackNs {
    fn new() -> Self {
        CallbackNs {
            functions: Vec::new(),
            mode: Mode::None,
        }
    }

    fn set(&mut self, name: Vec<u8>, cb: Value) {
        match self.functions.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = cb,
            None => self.functions.push((name, cb)),
        }
    }
}

/// php_dom_xpath_callbacks
#[derive(Default)]
pub(crate) struct Callbacks {
    php_ns: RefCell<Option<CallbackNs>>,
    namespaces: RefCell<Vec<(Vec<u8>, CallbackNs)>>,
    /// Nodes and arrays handed to or returned by callbacks, kept alive
    /// for the context's lifetime.
    pub node_list: RefCell<Vec<Value>>,
}

/// php_dom_xpath_nodeset_evaluation_mode
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum NodesetMode {
    ToString,
    ToNodeset,
}

/// php_dom_xpath_callbacks_proxy_factory: the object for a node handed to a
/// callback.
pub(crate) type ProxyFactory<'a> = &'a dyn Fn(&mut Cx, *mut XmlNode) -> Result<Value, Thrown>;

impl Callbacks {
    /// php_dom_xpath_callbacks_dtor
    pub fn clear(&self) {
        let php_ns = self.php_ns.take();
        let namespaces = self.namespaces.take();
        drop((php_ns, namespaces));
        self.clean_node_list();
    }

    /// php_dom_xpath_callbacks_clean_node_list
    pub fn clean_node_list(&self) {
        let list = self.node_list.take();
        drop(list);
    }

    /// php_dom_xpath_callbacks_get_gc
    pub fn get_gc(&self, out: &mut Vec<Value>) {
        let (Ok(list), Ok(php_ns), Ok(namespaces)) = (
            self.node_list.try_borrow(),
            self.php_ns.try_borrow(),
            self.namespaces.try_borrow(),
        ) else {
            return;
        };
        out.extend(list.iter().cloned());
        for ns in php_ns.iter().chain(namespaces.iter().map(|(_, ns)| ns)) {
            out.extend(ns.functions.iter().map(|(_, cb)| cb.clone()));
        }
    }

    /// php_dom_xpath_callbacks_delayed_lib_registration: every function of
    /// a custom namespace, as (namespace, name).
    pub fn delayed_lib_registration(&self, mut register: impl FnMut(&[u8], &[u8])) {
        for (uri, ns) in self.namespaces.borrow().iter() {
            for (name, _) in &ns.functions {
                register(uri, name);
            }
        }
    }

    /// registerPHPFunctions(): php_dom_xpath_callbacks_update_method_handler
    /// for php's own namespace, with the argument's zpp
    /// (Z_PARAM_ARRAY_HT_OR_STR_OR_NULL). `pname` is the parameter's name.
    pub fn update_method_handler(
        &self,
        cx: &mut Cx,
        restrict: Value,
        pname: &str,
    ) -> Result<(), Thrown> {
        let mode = match restrict {
            Value::Array(ht) => {
                for (k, entry) in ht.iter() {
                    let entry = super::deref(entry);
                    if let Some(why) = cx.host.check_callable(&entry)? {
                        return Err(Thrown::type_error(format!(
                            "{}(): Argument #1 (${pname}) must be an array with valid callbacks as values, {why}",
                            cx.fname
                        )));
                    }
                    let name = match k {
                        ArrayKey::Str(s) => s.as_bytes().to_vec(),
                        ArrayKey::Int(_) => crate::ext::libxml::io::to_string(cx.host, &entry)?,
                    };
                    if !valid_callback_name(&name, false) {
                        return Err(crate::zend::zpp::value_error(
                            &cx.fname,
                            1,
                            pname,
                            "must be an array containing valid callback names",
                        ));
                    }
                    self.php_ns
                        .borrow_mut()
                        .get_or_insert_with(CallbackNs::new)
                        .set(name, entry);
                }
                Mode::Set
            }
            Value::Null => Mode::All,
            v => {
                // Scalars and Stringable objects become strings, anything
                // else is a TypeError.
                let ok = match &v {
                    Value::Object(_) => cx
                        .host
                        .object_class_name(&v)
                        .and_then(|c| cx.host.resolve_class(&c))
                        .is_some_and(|id| cx.host.class_has_method(id, b"__tostring")),
                    Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Str(_) => true,
                    _ => false,
                };
                if !ok {
                    return Err(Thrown::type_error(format!(
                        "{}(): Argument #1 (${pname}) must be of type array|string|null, {} given",
                        cx.fname,
                        crate::zend::zpp::zval_value_name(cx.host, &v)
                    )));
                }
                let name = crate::ext::libxml::io::to_string(cx.host, &v)?;
                if !valid_callback_name(&name, false) {
                    return Err(crate::zend::zpp::value_error(
                        &cx.fname,
                        1,
                        pname,
                        "must be a valid callback name",
                    ));
                }
                let cb = Value::str(name.clone());
                if let Some(why) = cx.host.check_callable(&cb)? {
                    return Err(Thrown::type_error(format!(
                        "{}(): Argument #1 (${pname}) must be a callable, {why}",
                        cx.fname
                    )));
                }
                self.php_ns
                    .borrow_mut()
                    .get_or_insert_with(CallbackNs::new)
                    .set(name, cb);
                Mode::Set
            }
        };
        self.php_ns
            .borrow_mut()
            .get_or_insert_with(CallbackNs::new)
            .mode = mode;
        Ok(())
    }

    /// registerPHPFunctionNS(): its zpp and
    /// php_dom_xpath_callbacks_update_single_method_handler. `reserved` is
    /// the namespace of php's own functions. Answers the namespace and name.
    pub fn update_single_method_handler(
        &self,
        cx: &mut Cx,
        args: &[Value],
        reserved: &str,
    ) -> Result<(rhp_values::PhpStr, rhp_values::PhpStr), Thrown> {
        let ns = super::bytes(args, 0);
        let name = super::bytes(args, 1);
        let callable = super::arg(args, 2);
        for (i, (s, p)) in [(&ns, "namespaceURI"), (&name, "name")].iter().enumerate() {
            if s.contains(&0) {
                return Err(crate::zend::zpp::value_error(
                    &cx.fname,
                    i + 1,
                    p,
                    "must not contain any null bytes",
                ));
            }
        }
        if let Some(why) = cx.host.check_callable(&callable)? {
            return Err(Thrown::type_error(format!(
                "{}(): Argument #3 ($callable) must be a valid callback, {why}",
                cx.fname
            )));
        }
        if *ns == *reserved.as_bytes() {
            return Err(crate::zend::zpp::value_error(
                &cx.fname,
                1,
                "namespaceURI",
                &format!("must not be \"{reserved}\" because it is reserved by PHP"),
            ));
        }
        if !valid_callback_name(&name, true) {
            return Err(crate::zend::zpp::value_error(
                &cx.fname,
                2,
                "name",
                "must be a valid callback name",
            ));
        }
        let mut namespaces = self.namespaces.borrow_mut();
        let idx = match namespaces.iter().position(|(n, _)| ns == n[..]) {
            Some(i) => i,
            None => {
                namespaces.push((ns.to_vec(), CallbackNs::new()));
                namespaces.len() - 1
            }
        };
        let entry = &mut namespaces[idx].1;
        entry.set(name.to_vec(), callable);
        entry.mode = Mode::Set;
        Ok((ns, name))
    }

    /// php_dom_xpath_callback_cleanup_args: objects and arrays stay alive.
    fn keep_args(&self, params: Vec<Value>) {
        let mut list = self.node_list.borrow_mut();
        for p in params {
            if matches!(p, Value::Object(_) | Value::Array(_)) {
                list.push(p);
            }
        }
    }

    /// php_dom_xpath_callback_dispatch
    fn dispatch(
        &self,
        cx: &mut Cx,
        ctxt: *mut sys::xmlXPathParserContext,
        ns: Option<&[u8]>,
        params: &[Value],
        function: &[u8],
    ) -> Result<(), Thrown> {
        let find = |c: Option<&CallbackNs>| match c {
            None => (Mode::None, None),
            Some(c) => (
                c.mode,
                c.functions
                    .iter()
                    .find(|(k, _)| k.as_slice() == function)
                    .map(|(_, v)| v.clone()),
            ),
        };
        let (mode, cb) = match ns {
            None => find(self.php_ns.borrow().as_ref()),
            Some(n) => find(
                self.namespaces
                    .borrow()
                    .iter()
                    .find(|(k, _)| k.as_slice() == n)
                    .map(|(_, v)| v),
            ),
        };
        // zend_call_function does nothing with an exception pending. (What a
        // registered function that threw leaves on libxml2's stack in php,
        // nothing, ends the evaluation.)
        if ffi::exception_pending() && (mode == Mode::All || cb.is_some()) {
            if mode == Mode::Set {
                ffi::end_calls();
            }
            push(ctxt, unsafe { sys::xmlXPathNewString(c"".as_ptr().cast()) });
            return Ok(());
        }
        let retval = match mode {
            Mode::None => return Err(Thrown::error("Error", "No callbacks were registered")),
            Mode::All => {
                let f = Value::str(function);
                if let Some(why) = cx.host.check_callable(&f)? {
                    return Err(Thrown::error(
                        "Error",
                        format!(
                            "Invalid callback {}, {why}",
                            rhp_values::text::lossless(function)
                        ),
                    ));
                }
                cx.host.call_callable(&f, params)?
            }
            Mode::Set => match cb {
                Some(cb) => cx
                    .host
                    .call_callable(&cb, params)
                    .inspect_err(|_| ffi::end_calls())?,
                None => {
                    return Err(Thrown::error(
                        "Error",
                        format!(
                            "No callback handler \"{}\" registered",
                            rhp_values::text::lossless(function)
                        ),
                    ))
                }
            },
        };
        let obj = match &retval {
            Value::Object(_) => {
                // dom_get_node_ce(php_dom_follow_spec_node(document))
                let ce: &[u8] = unsafe {
                    let doc = sys::rhp_xml_xpath_doc(sys::rhp_xml_xpath_parser_context(ctxt));
                    if !doc.is_null() && nscompat::follow_spec_node(doc.cast()) {
                        b"Dom\\Node"
                    } else {
                        b"DOMNode"
                    }
                };
                let is_node = cx
                    .host
                    .object_class_name(&retval)
                    .is_some_and(|c| cx.host.reflect_is_a(&c, ce));
                if !is_node {
                    return Err(Thrown::type_error(
                        "Only objects that are instances of DOM nodes can be converted to an XPath expression",
                    ));
                }
                self.node_list.borrow_mut().push(retval.clone());
                let n = intern_of(&retval).map_or(ptr::null_mut(), |d| d.node());
                unsafe { sys::xmlXPathNewNodeSet(n) }
            }
            Value::Bool(b) => unsafe { sys::xmlXPathNewBoolean(*b as c_int) },
            v => {
                let s = crate::ext::libxml::io::to_string(cx.host, v)?;
                let cs = c(&s);
                unsafe { sys::xmlXPathNewString(cs.as_ptr()) }
            }
        };
        push(ctxt, obj);
        Ok(())
    }

    /// php_dom_xpath_callbacks_call_php_ns
    pub fn call_php_ns(
        &self,
        ctxt: *mut sys::xmlXPathParserContext,
        nargs: c_int,
        mode: NodesetMode,
        proxy_factory: ProxyFactory,
    ) {
        call_function(ctxt, nargs, |cx| {
            if nargs == 0 {
                return Err(Thrown::error(
                    "Error",
                    "Function name must be passed as the first argument",
                ));
            }
            let params = fetch_args(cx, ctxt, (nargs - 1).max(0) as usize, mode, proxy_factory)?;
            let obj = pop(ctxt);
            let r = unsafe {
                if obj.is_null() || (*obj).stringval.is_null() {
                    Err(Thrown::type_error("Handler name must be a string"))
                } else {
                    let name = sys::cstr((*obj).stringval).to_vec();
                    self.dispatch(cx, ctxt, None, &params, &name)
                }
            };
            unsafe { sys::xmlXPathFreeObject(obj) };
            self.keep_args(params);
            r
        });
    }

    /// php_dom_xpath_callbacks_call_custom_ns
    pub fn call_custom_ns(
        &self,
        ctxt: *mut sys::xmlXPathParserContext,
        nargs: c_int,
        mode: NodesetMode,
        proxy_factory: ProxyFactory,
    ) {
        call_function(ctxt, nargs, |cx| {
            let (function, uri) = unsafe {
                let ctx = sys::rhp_xml_xpath_parser_context(ctxt);
                let mut uri = ptr::null();
                let f = sys::rhp_xml_xpath_function(ctx, &mut uri);
                (sys::cstr(f).to_vec(), sys::cstr(uri).to_vec())
            };
            let params = fetch_args(cx, ctxt, nargs.max(0) as usize, mode, proxy_factory)?;
            let r = self.dispatch(cx, ctxt, Some(&uri), &params, &function);
            self.keep_args(params);
            r
        });
    }
}

/// php_dom_xpath_is_callback_name_valid
fn valid_callback_name(name: &[u8], ncname: bool) -> bool {
    if name.is_empty() || name.contains(&0) {
        return false;
    }
    if ncname {
        let cn = c(name);
        return unsafe { sys::xmlValidateNCName(cn.as_ptr(), 0) } == 0;
    }
    true
}

fn pop(ctxt: *mut sys::xmlXPathParserContext) -> *mut XmlXPathObject {
    unsafe { sys::rhp_xml_xpath_value_pop(ctxt) }
}

fn push(ctxt: *mut sys::xmlXPathParserContext, obj: *mut XmlXPathObject) {
    unsafe { sys::rhp_xml_xpath_value_push(ctxt, obj) }
}

/// php_dom_xpath_callbacks_clean_argument_stack
pub(crate) fn clean_argument_stack(ctxt: *mut sys::xmlXPathParserContext, n: c_int) {
    for _ in 0..n {
        unsafe { sys::xmlXPathFreeObject(pop(ctxt)) };
    }
}

/// php_dom_xpath_callback_fetch_args
fn fetch_args(
    cx: &mut Cx,
    ctxt: *mut sys::xmlXPathParserContext,
    count: usize,
    mode: NodesetMode,
    proxy_factory: ProxyFactory,
) -> Result<Vec<Value>, Thrown> {
    let mut params = vec![Value::Null; count];
    for slot in params.iter_mut().rev() {
        let obj = pop(ctxt);
        if obj.is_null() {
            continue;
        }
        let v = unsafe {
            match (*obj).type_ {
                sys::XPATH_STRING => xs((*obj).stringval),
                sys::XPATH_BOOLEAN => Value::Bool((*obj).boolval != 0),
                sys::XPATH_NUMBER => Value::Float((*obj).floatval),
                sys::XPATH_NODESET if mode == NodesetMode::ToNodeset => {
                    let set = (*obj).nodesetval;
                    let mut arr = PhpArray::new();
                    if !set.is_null() {
                        for i in 0..(*set).nodeNr.max(0) as usize {
                            let node = *(*set).nodeTab.add(i);
                            let child = if (*node).type_ == sys::XML_NAMESPACE_DECL {
                                namespace_arg(cx, node, proxy_factory)
                            } else {
                                proxy_factory(cx, node)
                            };
                            match child {
                                Ok(ch) => arr.push(ch),
                                Err(e) => {
                                    sys::xmlXPathFreeObject(obj);
                                    return Err(e);
                                }
                            }
                        }
                    }
                    Value::Array(arr)
                }
                _ => {
                    Value::str(sys::take_string(sys::xmlXPathCastToString(obj)).unwrap_or_default())
                }
            }
        };
        unsafe { sys::xmlXPathFreeObject(obj) };
        *slot = v;
    }
    Ok(params)
}

/// A DOMNameSpaceNode for a namespace node of a node-set, whose element
/// libxml2 keeps in the copy's `next`.
fn namespace_arg(
    cx: &mut Cx,
    node: *mut XmlNode,
    proxy_factory: ProxyFactory,
) -> Result<Value, Thrown> {
    let original = node as *mut sys::XmlNs;
    let parent = proxy_factory(cx, unsafe { (*original).next } as *mut XmlNode)?;
    let parent_intern = intern_of(&parent).expect("a node object");
    super::node::create_fake_namespace_decl(cx, parent_intern.node(), original, &parent_intern)
}

/// Run one PHP function call for libxml2: on failure (or once something
/// was thrown) a "" sentinel keeps the stack balanced.
fn call_function(
    ctxt: *mut sys::xmlXPathParserContext,
    nargs: c_int,
    call: impl FnOnce(&mut Cx) -> Result<(), Thrown>,
) {
    ffi::guard((), || {
        if ffi::aborted() && !ffi::exception_pending() {
            clean_argument_stack(ctxt, nargs);
            push(ctxt, unsafe { sys::xmlXPathNewString(c"".as_ptr().cast()) });
            return;
        }
        let ok = ffi::call_host(|host| {
            let mut cx = Cx {
                host,
                fname: ffi::fname(),
                quiet: false,
                lazy_fname: false,
            };
            Ok(call(&mut cx))
        });
        let ok = match ok {
            Some(Ok(())) => Some(()),
            Some(Err(t)) => {
                ffi::chain(t);
                None
            }
            None => None,
        };
        if ok.is_none() {
            push(ctxt, unsafe { sys::xmlXPathNewString(c"".as_ptr().cast()) });
        }
    })
}
