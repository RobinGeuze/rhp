//! XSLTProcessor's methods: php-src ext/xsl/xsltprocessor.c.

use std::ffi::{c_int, c_void, CStr};
use std::ptr;
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, PhpStr, Value};

use super::sys::{self, xsltStylesheet, xsltTransformContext};
use super::{intern, XslObject, XSL_SECPREF_NONE};
use crate::ext::dom::xpath_callbacks::{clean_argument_stack, NodesetMode};
use crate::ext::dom::{self, Cx, Kind};
use crate::ext::libxml::node::{self as lxn, ClassType, NodeObject};
use crate::ext::libxml::sys::{self as xml, xmlXPathParserContext, XmlDoc, XmlNode, XmlNs};
use crate::ext::libxml::{ffi, import_node};
use crate::zend::object_handlers::{self, CloneObj};
use crate::zend::zpp;
use crate::{Host, Thrown};

const XSLT_NAMESPACE: &[u8] = b"http://www.w3.org/1999/XSL/Transform";
const PHP_XSL_NS: &str = "http://php.net/xsl";

type Method = fn(&mut Cx, &Value, &[Value]) -> Result<Value, Thrown>;

/// `__xsl("XSLTProcessor::method", $this, ...$args)`
pub(super) fn fn_xsl(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = conv::to_str(&arg(args, 0));
    let m: Method = match name.as_bytes() {
        b"XSLTProcessor::importStylesheet" => import_stylesheet,
        b"XSLTProcessor::transformToDoc" => transform_to_doc,
        b"XSLTProcessor::transformToUri" => transform_to_uri,
        b"XSLTProcessor::transformToXml" => transform_to_xml,
        b"XSLTProcessor::setParameter" => set_parameter,
        b"XSLTProcessor::getParameter" => get_parameter,
        b"XSLTProcessor::removeParameter" => remove_parameter,
        b"XSLTProcessor::registerPHPFunctions" => register_php_functions,
        b"XSLTProcessor::registerPHPFunctionNS" => register_php_function_ns,
        b"XSLTProcessor::setProfiling" => set_profiling,
        b"XSLTProcessor::setSecurityPrefs" => set_security_prefs,
        b"XSLTProcessor::getSecurityPrefs" => get_security_prefs,
        _ => unreachable!("the prelude names a method"),
    };
    let null = Value::Null;
    let this = args.get(1).unwrap_or(&null);
    let mut cx = Cx {
        host,
        fname: String::from_utf8_lossy(&name).into_owned(),
        quiet: false,
        lazy_fname: false,
    };
    m(&mut cx, this, &args[2.min(args.len())..])
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).map(deref).unwrap_or(Value::Null)
}

fn cs(s: &[u8]) -> Vec<u8> {
    xml::cbytes(s)
}

/// zend_argument_error of the class's own checks.
fn arg_error(cx: &Cx, class: &'static str, n: usize, pname: &str, msg: &str) -> Thrown {
    Thrown::Error {
        class,
        message: format!("{}(): Argument #{n} (${pname}) {msg}", cx.fname),
    }
}

// ---- the functions a stylesheet calls ----

/// The processor of a running transformation (xsl_ext_fetch_intern).
fn fetch_intern(ctxt: *mut xmlXPathParserContext) -> Option<Rc<XslObject>> {
    let fail = |msg: &CStr| unsafe { sys::rhp_xsl_generic_error(msg.as_ptr()) };
    if !ffi::has_host() {
        fail(c"xsltExtFunctionTest: Function called from outside of PHP\n");
        return None;
    }
    unsafe {
        let tctxt = sys::xsltXPathGetTransformContext(ctxt);
        if tctxt.is_null() {
            fail(c"xsltExtFunctionTest: failed to get the transformation context\n");
            return None;
        }
        let p = sys::rhp_xsl_ctxt_private(tctxt) as *const XslObject;
        if p.is_null() {
            fail(c"xsltExtFunctionTest: failed to get the internal object\n");
            return None;
        }
        // The transforming builtin holds a reference to the payload.
        Rc::increment_strong_count(p);
        Some(Rc::from_raw(p))
    }
}

/// xsl_proxy_factory
fn proxy_factory(
    cx: &mut Cx,
    mut node: *mut XmlNode,
    source: &NodeObject,
    ctxt: *mut xmlXPathParserContext,
) -> Result<Value, Thrown> {
    // Upon freeing libxslt's context, every document that is not the *main*
    // document will be freed by libxslt. A node of such a document that gets
    // to userland would be freed twice: by the cleanup of the context, and by
    // our own reference counting. So it is copied. The nodes of the main
    // document are not: changes reach the original, and a copy has no parent.
    let document = source.document.get();
    unsafe {
        if (*node).doc != sys::rhp_xsl_main_doc(ctxt) {
            node = xml::xmlDocCopyNode(node, (*document).ptr, 1);
            if node.is_null() {
                return Ok(Value::Null);
            }
        }
    }
    dom::create_object_in(cx, node, document)
}

fn call_function(ctxt: *mut xmlXPathParserContext, nargs: c_int, mode: NodesetMode, custom: bool) {
    ffi::guard((), || {
        let Some(intern) = fetch_intern(ctxt) else {
            clean_argument_stack(ctxt, nargs);
            return;
        };
        let source = intern.doc.borrow().clone();
        let Some(source) = source else {
            clean_argument_stack(ctxt, nargs);
            return;
        };
        let factory = |cx: &mut Cx, node: *mut XmlNode| proxy_factory(cx, node, &source, ctxt);
        if custom {
            intern
                .xpath_callbacks
                .call_custom_ns(ctxt, nargs, mode, &factory);
        } else {
            intern
                .xpath_callbacks
                .call_php_ns(ctxt, nargs, mode, &factory);
        }
    })
}

pub(super) unsafe extern "C" fn ext_function_string_php(
    ctxt: *mut xmlXPathParserContext,
    nargs: c_int,
) {
    call_function(ctxt, nargs, NodesetMode::ToString, false);
}

pub(super) unsafe extern "C" fn ext_function_object_php(
    ctxt: *mut xmlXPathParserContext,
    nargs: c_int,
) {
    call_function(ctxt, nargs, NodesetMode::ToNodeset, false);
}

unsafe extern "C" fn ext_function_trampoline(ctxt: *mut xmlXPathParserContext, nargs: c_int) {
    call_function(ctxt, nargs, NodesetMode::ToNodeset, true);
}

// ---- importStylesheet ----

/// xsl_add_ns_def: the modern DOM keeps declarations as attributes only;
/// libxslt reads `nsDef`.
unsafe fn add_ns_def(node: *mut XmlNode) {
    unsafe {
        if (*node).type_ != xml::XML_ELEMENT_NODE {
            return;
        }
        let mut attr = (*node).properties;
        while !attr.is_null() {
            if dom::is_xmlns_attribute(attr) {
                let ns = xml::rhp_xml_malloc(std::mem::size_of::<XmlNs>()) as *mut XmlNs;
                if ns.is_null() {
                    return;
                }
                let value = cs(&lxn::attr_value(attr));
                ptr::write_bytes(ns, 0, 1);
                (*ns).type_ = xml::XML_LOCAL_NAMESPACE;
                (*ns).href = xml::xmlStrdup(value.as_ptr());
                (*ns).prefix = if (*(*attr).ns).prefix.is_null() {
                    ptr::null_mut()
                } else {
                    xml::xmlStrdup((*attr).name)
                };
                (*ns).next = (*node).nsDef;
                (*node).nsDef = ns;
            }
            attr = (*attr).next;
        }
    }
}

/// xsl_add_ns_defs
unsafe fn add_ns_defs(doc: *mut XmlDoc) {
    let base = doc as *mut XmlNode;
    unsafe {
        let mut node = (*base).children;
        while !node.is_null() {
            add_ns_def(node);
            node = dom::next_in_tree_order(node, base);
        }
    }
}

/// Whether the stylesheet has a top-level xsl:key.
unsafe fn uses_keys(sheet: *mut xsltStylesheet) -> bool {
    unsafe {
        let root = xml::xmlDocGetRootElement(sys::rhp_xsl_style_doc(sheet));
        if root.is_null() {
            return false;
        }
        let mut node = (*root).children;
        while !node.is_null() {
            if (*node).type_ == xml::XML_ELEMENT_NODE
                && xml::cstr((*node).name) == b"key"
                && !(*node).ns.is_null()
                && xml::cstr((*(*node).ns).href) == XSLT_NAMESPACE
            {
                return true;
            }
            node = (*node).next;
        }
        false
    }
}

fn import_stylesheet(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let mut docp = arg(args, 0);
    let intern = intern(this);
    if intern.transform_depth.get() > 0 {
        return Err(Thrown::error(
            "Error",
            "Cannot call XSLTProcessor::importStylesheet() while a transformation is in progress",
        ));
    }
    let Some((nodep, _)) = import_node(cx.host, &docp)? else {
        return Err(arg_error(
            cx,
            "TypeError",
            1,
            "stylesheet",
            "must be a valid XML node",
        ));
    };
    if object_handlers::handlers_of(cx.host, &docp)
        .is_some_and(|h| matches!(h.clone_obj, CloneObj::None))
    {
        return Err(arg_error(
            cx,
            "TypeError",
            1,
            "stylesheet",
            "must be a cloneable node",
        ));
    }
    // For non-document nodes, resolve the ownerDocument and clone that
    // instead as xsltParseStylesheetProcess may free nodes in the document.
    unsafe {
        let t = (*nodep).type_;
        if t != xml::XML_DOCUMENT_NODE && t != xml::XML_HTML_DOCUMENT_NODE {
            if (*nodep).doc.is_null() {
                return Err(arg_error(
                    cx,
                    "ValueError",
                    1,
                    "stylesheet",
                    "must be part of a document",
                ));
            }
            let document = dom::node_object_document(&docp);
            docp = dom::create_object_in(cx, (*nodep).doc.cast(), document)?;
        }
    }
    // libxslt uses _private, so we must copy the imported stylesheet
    // document otherwise the node proxies will be a mess. We will clone the
    // object and detach the libxml internals later.
    let clone = cx.host.clone_object(&docp, &PhpArray::new())?;
    drop(docp);
    let clone_document = dom::node_object_document(&clone);
    let nodep = import_node(cx.host, &clone)?.map_or(ptr::null_mut(), |(n, _)| n);
    let retained = match &clone {
        Value::Object(h) => Rc::strong_count(h) > 1,
        _ => false,
    };
    if clone_document.is_null()
        || nodep.is_null()
        || retained
        || unsafe { (*clone_document).refcount } > 1
    {
        cx.host.release_value(clone)?;
        return Err(arg_error(
            cx,
            "ValueError",
            1,
            "stylesheet",
            "must not have its clone retained by __clone()",
        ));
    }
    let newdoc = unsafe { (*nodep).doc };
    let (sheet, thrown) = ffi::with_host_keep(cx.host, &cx.fname, || unsafe {
        let mut saved = [0 as c_int; 6];
        xml::rhp_xml_sanitize_globals(saved.as_mut_ptr());
        sys::rhp_xsl_stylesheet_globals();
        if (*clone_document).class_type == ClassType::Modern {
            add_ns_defs(newdoc);
        }
        let sheet = sys::xsltParseStylesheetDoc(newdoc);
        xml::rhp_xml_restore_globals(saved.as_ptr());
        sheet
    });
    if sheet.is_null() {
        cx.host.release_value(clone)?;
        return thrown.map_or(Ok(Value::Bool(false)), Err);
    }

    // Detach object. The namespace mappings need to be kept alive. This is
    // stored in the ref obj outside of libxml2, but that means that the sheet
    // won't keep it alive unlike with namespaces from old DOM.
    unsafe {
        (*clone_document).ptr = ptr::null_mut();
        let old = intern.sheet_ref_obj.replace(clone_document);
        if !old.is_null() {
            lxn::decrement_doc_ref_directly(old);
        }
        (*clone_document).refcount += 1;
    }
    let released = cx.host.release_value(clone);

    // With xsl:key we have to clone the document _always_ before a
    // transformation. (xsl:key elements may only occur at the top level.)
    let clone_docu = match cx.host.object_prop(this, b"cloneDocument") {
        Some(v) => object_handlers::is_true(cx.host, &deref(&v))?,
        None => false,
    };
    if clone_docu || unsafe { uses_keys(sheet) } {
        intern.has_keys.set(true);
    }

    intern.free_sheet();
    intern.ptr.set(sheet);
    released?;
    thrown.map_or(Ok(Value::Bool(true)), Err)
}

// ---- transformations ----

/// php_xsl_xslt_apply_params
fn apply_params(
    cx: &mut Cx,
    ctxt: *mut xsltTransformContext,
    intern: &XslObject,
) -> Result<(), Thrown> {
    let params = intern.parameter.borrow().clone();
    for (key, value) in params {
        let (k, v) = (cs(&key), cs(&value));
        let result =
            cx.with_libxml(|| unsafe { sys::xsltQuoteOneUserParam(ctxt, k.as_ptr(), v.as_ptr()) })?;
        if result < 0 {
            cx.warn(&format!(
                "Could not apply parameter \"{}\"",
                rhp_values::text::lossless(&key)
            ))?;
            break;
        }
    }
    Ok(())
}

/// The value of an integer property, cut to libxslt's `int` as C does.
fn int_prop(cx: &mut Cx, this: &Value, name: &[u8]) -> c_int {
    let v = cx.host.object_prop(this, name).map(|v| deref(&v));
    conv::to_int(&v.unwrap_or(Value::Int(0))) as c_int
}

/// What a transformation made (NULL: nothing), and what PHP code it ran
/// threw: php goes on with the result and the exception pending.
type Applied = (*mut XmlDoc, Option<Thrown>);

/// php_xsl_apply_stylesheet
fn apply_stylesheet(
    cx: &mut Cx,
    this: &Value,
    intern: &Rc<XslObject>,
    docp: &Value,
) -> Result<Applied, Thrown> {
    let node = import_node(cx.host, docp)?.map_or(ptr::null_mut(), |(n, _)| n);
    let mut doc = if node.is_null() {
        ptr::null_mut()
    } else {
        unsafe { (*node).doc }
    };
    if doc.is_null() {
        return Err(arg_error(
            cx,
            "TypeError",
            1,
            "document",
            "must be a valid XML node",
        ));
    }
    let style = intern.ptr.get();
    if style.is_null() {
        return Err(Thrown::error(
            "Error",
            format!(
                "{}() can only be called after a stylesheet has been imported",
                cx.fname
            ),
        ));
    }

    intern.transform_depth.set(intern.transform_depth.get() + 1);

    let mut warned = None;
    let mut f: *mut libc::FILE = ptr::null_mut();
    let profiling = intern.profiling.borrow().clone();
    if let Some(path) = profiling {
        match crate::main::fopen_wrappers::check(cx.host, &cx.fname, &path, true) {
            Ok(true) => {
                let full = cs(&crate::zend::virtual_cwd::expand_filepath(&path));
                f = unsafe { libc::fopen(full.as_ptr().cast(), c"w".as_ptr()) };
            }
            Ok(false) => {}
            Err(t) => warned = Some(t),
        }
    }

    // `intern->doc`; a transformation inside a callback puts the outer one's
    // back.
    let source = Rc::new(NodeObject::default());
    if intern.has_keys.get() {
        doc = unsafe { xml::xmlCopyDoc(doc, 1) };
    } else {
        source.document.set(dom::node_object_document(docp));
    }
    lxn::increment_doc_ref(&source, doc);
    let outer = intern.doc.replace(Some(source.clone()));

    let (newdocp, mut thrown) = match warned {
        Some(t) => (ptr::null_mut(), Some(t)),
        None => run(cx, this, intern, style, doc, f),
    };

    unsafe {
        if !f.is_null() {
            libc::fclose(f);
        }
    }
    intern.doc.replace(outer);
    let depth = intern.transform_depth.get() - 1;
    // The outer transformation's nodes stay alive until it ends.
    if depth == 0 {
        let mut list = PhpArray::new();
        for v in intern.xpath_callbacks.node_list.take() {
            list.push(v);
        }
        if let Err(t) = cx.host.release_value(Value::Array(list)) {
            thrown = Some(match thrown.take() {
                Some(previous) => cx.host.chain_thrown(t, previous),
                None => t,
            });
        }
    }
    lxn::decrement_doc_ref(&source);
    intern.transform_depth.set(depth);
    Ok((newdocp, thrown))
}

/// The part of php_xsl_apply_stylesheet with a transformation context.
fn run(
    cx: &mut Cx,
    this: &Value,
    intern: &Rc<XslObject>,
    style: *mut xsltStylesheet,
    doc: *mut XmlDoc,
    f: *mut libc::FILE,
) -> Applied {
    struct Ctxt(*mut xsltTransformContext, *mut sys::xsltSecurityPrefs);
    impl Drop for Ctxt {
        fn drop(&mut self) {
            unsafe {
                sys::xsltFreeTransformContext(self.0);
                if !self.1.is_null() {
                    sys::xsltFreeSecurityPrefs(self.1);
                }
            }
        }
    }
    let ctxt = ffi::with_host_keep(cx.host, &cx.fname, || unsafe {
        sys::xsltNewTransformContext(style, doc)
    });
    let mut guard = match ctxt {
        (c, None) if !c.is_null() => Ctxt(c, ptr::null_mut()),
        (c, t) => {
            if !c.is_null() {
                unsafe { sys::xsltFreeTransformContext(c) };
            }
            return (ptr::null_mut(), t);
        }
    };
    let ctxt = guard.0;
    unsafe { sys::rhp_xsl_ctxt_set_private(ctxt, Rc::as_ptr(intern) as *mut c_void) };

    if let Err(t) = apply_params(cx, ctxt, intern) {
        return (ptr::null_mut(), Some(t));
    }

    let xinclude = match cx.host.object_prop(this, b"doXInclude") {
        Some(v) => conv::to_bool(&deref(&v)),
        None => false,
    };
    let max_depth = int_prop(cx, this, b"maxTemplateDepth");
    let max_vars = int_prop(cx, this, b"maxTemplateVars");
    unsafe { sys::rhp_xsl_ctxt_set_limits(ctxt, xinclude as c_int, max_depth, max_vars) };

    // if securityPrefs is set to NONE, we don't have to do any checks, but
    // otherwise...
    let prefs = intern.security_prefs.get();
    let mut prefs_error = false;
    if prefs != XSL_SECPREF_NONE {
        unsafe {
            guard.1 = sys::xsltNewSecurityPrefs();
            prefs_error = sys::rhp_xsl_set_security_prefs(ctxt, guard.1, prefs) == 0;
        }
    }

    intern
        .xpath_callbacks
        .delayed_lib_registration(|ns, name| unsafe {
            sys::xsltRegisterExtFunction(
                ctxt,
                cs(name).as_ptr(),
                cs(ns).as_ptr(),
                Some(ext_function_trampoline),
            );
        });

    if prefs_error {
        let r = cx.warn(
            "Can't set libxslt security properties, not doing transformation for security reasons",
        );
        return (ptr::null_mut(), r.err());
    }
    unsafe { sys::rhp_xsl_keep_stripped(ctxt, doc) };
    ffi::with_host_keep(cx.host, &cx.fname, || unsafe {
        ffi::set_stop(move || sys::rhp_xsl_ctxt_stop(ctxt));
        sys::xsltApplyStylesheetUser(style, doc, ptr::null_mut(), ptr::null(), f, ctxt)
    })
}

/// Frees a result document.
struct OwnedDoc(*mut XmlDoc);

impl Drop for OwnedDoc {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { xml::xmlFreeDoc(self.0) };
        }
    }
}

fn transform_to_doc(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let intern = intern(this);
    let docp = arg(args, 0);
    let ret_class = zpp::class_param(
        cx.host,
        &arg(args, 1),
        (&cx.fname, 2, "returnClass"),
        None,
        true,
    )?;
    let (newdocp, thrown) = apply_stylesheet(cx, this, &intern, &docp)?;
    let mut newdocp = OwnedDoc(newdocp);
    if let Some(t) = thrown {
        return Err(t);
    }
    if newdocp.0.is_null() {
        return Ok(Value::Bool(false));
    }
    let Some(ret_class) = ret_class else {
        let doc = std::mem::replace(&mut newdocp.0, ptr::null_mut());
        return dom::create_object_in(cx, doc.cast(), ptr::null_mut());
    };

    let current = cx.host.object_class_name(&docp).unwrap_or_default();
    let mut root = current.clone();
    while let Some(parent) = cx
        .host
        .resolve_class(&root)
        .and_then(|id| cx.host.class_parent_name(id))
    {
        root = parent;
    }
    if !cx.host.reflect_is_a(&ret_class, &root) {
        return Err(arg_error(
            cx,
            "TypeError",
            2,
            "returnClass",
            &format!(
                "must be a class name compatible with {}, {} given",
                rhp_values::text::lossless(&current),
                rhp_values::text::lossless(&ret_class)
            ),
        ));
    }
    if crate::ext::simplexml::is_sxe_object(&docp) {
        let doc = std::mem::replace(&mut newdocp.0, ptr::null_mut());
        return crate::ext::simplexml::wrap_new_document(cx.host, &ret_class, doc);
    }
    // object_init_ex
    let v = cx
        .host
        .reflect_new_instance(&ret_class, Vec::new(), false)?;
    let doc = std::mem::replace(&mut newdocp.0, ptr::null_mut());
    match dom::ensure_intern(&v, || Kind::Node) {
        Some(d) => {
            lxn::increment_doc_ref(&d.base, doc);
            lxn::increment_node_ptr(&d.base, doc.cast(), &d.base);
        }
        None => unsafe { xml::xmlFreeDoc(doc) },
    }
    Ok(v)
}

fn transform_to_uri(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let intern = intern(this);
    let docp = arg(args, 0);
    let uri = zpp::path_param(cx.host, args, 1, &cx.fname, "uri")?;
    let (newdocp, mut thrown) = apply_stylesheet(cx, this, &intern, &docp)?;
    let newdocp = OwnedDoc(newdocp);
    if thrown.as_ref().is_some_and(|t| !t.is_catchable()) {
        return Err(thrown.expect("checked"));
    }
    let mut ret = -1;
    if !newdocp.0.is_null() {
        let uri = cs(&uri);
        let sheet = intern.ptr.get();
        // The streams see the exception that is pending: no user wrapper
        // runs, and what does not open says nothing.
        let raised = thrown.is_some();
        if let Some(t) = thrown.take() {
            cx.host.set_pending_throw(t);
        }
        let (r, t) = ffi::with_host_keep(cx.host, &cx.fname, || unsafe {
            sys::xsltSaveResultToFilename(uri.as_ptr().cast(), newdocp.0, sheet, 0)
        });
        thrown = if raised {
            cx.host.take_pending_throw().or(t)
        } else {
            t
        };
        ret = r;
    }
    match thrown {
        Some(t) => Err(t),
        None => Ok(Value::Int(ret as i64)),
    }
}

fn transform_to_xml(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let intern = intern(this);
    let docp = arg(args, 0);
    let (newdocp, thrown) = apply_stylesheet(cx, this, &intern, &docp)?;
    let newdocp = OwnedDoc(newdocp);
    if let Some(t) = thrown {
        return Err(t);
    }
    if newdocp.0.is_null() {
        return Ok(Value::Bool(false));
    }
    let sheet = intern.ptr.get();
    let mut text: *mut u8 = ptr::null_mut();
    let mut len: c_int = 0;
    let (ret, t) = ffi::with_host_keep(cx.host, &cx.fname, || unsafe {
        sys::xsltSaveResultToString(&mut text, &mut len, newdocp.0, sheet)
    });
    let out = unsafe {
        let out = (!text.is_null() && len > 0)
            .then(|| Value::str(std::slice::from_raw_parts(text, len as usize)));
        if !text.is_null() {
            xml::xml_free(text);
        }
        out
    };
    if let Some(t) = t {
        return Err(t);
    }
    if ret < 0 {
        return Ok(Value::Bool(false));
    }
    Ok(out.unwrap_or(Value::Null))
}

// ---- parameters ----

/// xsl_create_parameter_key
fn parameter_key(
    cx: &Cx,
    arg_num: usize,
    namespace: &[u8],
    name: &[u8],
) -> Result<Vec<u8>, Thrown> {
    if namespace.is_empty() {
        return Ok(name.to_vec());
    }
    // Clark notation already sets the namespace and we cannot have a double
    // namespace declaration.
    if name.first() == Some(&b'{') {
        return Err(arg_error(
            cx,
            "ValueError",
            arg_num,
            "name",
            "must not use clark notation when argument #1 ($namespace) is not empty",
        ));
    }
    // Cannot be a QName as that would cause a namespace lookup in the
    // document.
    if name.first() != Some(&b':') && name.contains(&b':') {
        return Err(arg_error(
            cx,
            "ValueError",
            arg_num,
            "name",
            "must not be a QName when argument #1 ($namespace) is not empty",
        ));
    }
    Ok([b"{", namespace, b"}", name].concat())
}

fn store_parameter(intern: &XslObject, key: Vec<u8>, value: Vec<u8>) {
    let mut params = intern.parameter.borrow_mut();
    match params.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => params.push((key, value)),
    }
}

/// setParameter()'s $name: Z_PARAM_ARRAY_HT_OR_STR.
fn array_or_string(cx: &mut Cx, v: Value) -> Result<Value, Thrown> {
    let strict = cx.host.caller_strict_types();
    match &v {
        Value::Array(_) | Value::Str(_) => return Ok(v),
        Value::Null if !strict => {
            let msg = format!(
                "{}(): Passing null to parameter #2 ($name) of type array|string is deprecated",
                cx.fname
            );
            cx.host
                .emit_diagnostic(crate::E_DEPRECATED, &rhp_values::text::bytes(&msg))?;
            return Ok(Value::str(""));
        }
        Value::Bool(_) | Value::Int(_) | Value::Float(_) if !strict => {
            return zpp::zval_get_string(cx.host, &v).map(Value::str);
        }
        Value::Object(_) if !strict => {
            if let Some(s) = object_handlers::to_string(cx.host, &v)? {
                return Ok(Value::str(s));
            }
        }
        _ => {}
    }
    let given = format!(
        "must be of type array|string, {} given",
        zpp::zval_value_name(cx.host, &v)
    );
    Err(arg_error(cx, "TypeError", 2, "name", &given))
}

fn set_parameter(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let namespace = zpp::path_param(cx.host, args, 0, &cx.fname, "namespace")?;
    let name = array_or_string(cx, arg(args, 1))?;
    let value = match arg(args, 2) {
        Value::Null => None,
        _ => Some(zpp::path_param(cx.host, args, 2, &cx.fname, "value")?),
    };
    let intern = intern(this);
    if let Value::Array(array) = name {
        if value.is_some() {
            return Err(arg_error(
                cx,
                "ValueError",
                3,
                "value",
                "must be null when argument #2 ($name) is an array",
            ));
        }
        for (k, entry) in array.iter() {
            let ArrayKey::Str(k) = k else {
                return Err(arg_error(
                    cx,
                    "TypeError",
                    2,
                    "name",
                    "must contain only string keys",
                ));
            };
            if k.as_bytes().contains(&0) {
                return Err(arg_error(
                    cx,
                    "ValueError",
                    3,
                    "value",
                    "must not contain keys with any null bytes",
                ));
            }
            let key = parameter_key(cx, 2, &namespace, k.as_bytes())?;
            let s = zpp::zval_get_string(cx.host, &deref(entry))?;
            if s.contains(&0) {
                return Err(arg_error(
                    cx,
                    "ValueError",
                    3,
                    "value",
                    "must not contain values with any null bytes",
                ));
            }
            store_parameter(&intern, key, s);
        }
        return Ok(Value::Bool(true));
    }
    let name = conv::to_str(&name);
    let Some(value) = value else {
        return Err(arg_error(
            cx,
            "ValueError",
            3,
            "value",
            "cannot be null when argument #2 ($name) is a string",
        ));
    };
    if name.contains(&0) {
        return Err(arg_error(
            cx,
            "ValueError",
            2,
            "name",
            "must not contain any null bytes",
        ));
    }
    let key = parameter_key(cx, 2, &namespace, &name)?;
    store_parameter(&intern, key, value);
    Ok(Value::Bool(true))
}

/// The key getParameter() and removeParameter() look up ("PP").
fn key_args(cx: &mut Cx, args: &[Value]) -> Result<Vec<u8>, Thrown> {
    let namespace = zpp::path_param(cx.host, args, 0, &cx.fname, "namespace")?;
    let name = zpp::path_param(cx.host, args, 1, &cx.fname, "name")?;
    parameter_key(cx, 2, &namespace, &name)
}

fn get_parameter(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let key = key_args(cx, args)?;
    let intern = intern(this);
    let params = intern.parameter.borrow();
    Ok(match params.iter().find(|(k, _)| *k == key) {
        Some((_, v)) => Value::str(v.clone()),
        None => Value::Bool(false),
    })
}

fn remove_parameter(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let key = key_args(cx, args)?;
    let intern = intern(this);
    let mut params = intern.parameter.borrow_mut();
    let i = params.iter().position(|(k, _)| *k == key);
    if let Some(i) = i {
        params.remove(i);
    }
    Ok(Value::Bool(i.is_some()))
}

// ---- callbacks and settings ----

fn register_php_functions(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    intern(this)
        .xpath_callbacks
        .update_method_handler(cx, arg(args, 0), "functions")?;
    Ok(Value::Null)
}

fn register_php_function_ns(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let _: (PhpStr, PhpStr) = intern(this)
        .xpath_callbacks
        .update_single_method_handler(cx, args, PHP_XSL_NS)?;
    Ok(Value::Null)
}

fn set_profiling(cx: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let filename = match arg(args, 0) {
        Value::Null => None,
        _ => Some(zpp::path_param(cx.host, args, 0, &cx.fname, "filename")?),
    };
    *intern(this).profiling.borrow_mut() = filename;
    Ok(Value::Bool(true))
}

fn set_security_prefs(_: &mut Cx, this: &Value, args: &[Value]) -> Result<Value, Thrown> {
    let prefs = conv::to_int(&arg(args, 0));
    Ok(Value::Int(intern(this).security_prefs.replace(prefs)))
}

fn get_security_prefs(_: &mut Cx, this: &Value, _: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(intern(this).security_prefs.get()))
}
