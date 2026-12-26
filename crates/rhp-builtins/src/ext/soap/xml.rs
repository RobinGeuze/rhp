//! ext/soap/php_xml.c: parsing for SOAP and the lookups in a tree.
//!
//! Every function here (and in the modules that build or read trees) takes
//! raw nodes of a document its caller keeps alive; that is the one safety
//! condition of all of them.

use std::ffi::{CStr, CString};
use std::rc::Rc;

use super::sys::*;
use super::SOAP_MAX_XML_DEPTH;
use crate::ext::libxml::sys::*;
use crate::ext::libxml::{ffi, swap_entity_loader_disabled};
use crate::{Host, Thrown};

pub(crate) type Node = *mut XmlNode;
pub(crate) type Attr = *mut XmlAttr;

/// A shared C string (php's `char *` fields of the SDL structs).
pub(crate) type Str = Rc<CStr>;

/// `s` up to its first NUL, as C reads it.
pub(crate) fn z(s: &[u8]) -> CString {
    let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    CString::new(&s[..end]).expect("cut at the NUL")
}

pub(crate) fn rcs(s: &[u8]) -> Str {
    Rc::from(z(s))
}

/// The bytes of a C string of libxml2 (empty for NULL), copied: a tree may
/// change while php code runs.
pub(crate) unsafe fn cs(p: *const xmlChar) -> Vec<u8> {
    cstr(p).to_vec()
}

/// The node's name as printf's `%s` shows it: a CDATA section has none.
pub(crate) unsafe fn shown_name(node: Node) -> Vec<u8> {
    if (*node).name.is_null() {
        return b"(null)".to_vec();
    }
    cs((*node).name)
}

pub(crate) fn zp(s: &CStr) -> *const xmlChar {
    s.as_ptr().cast()
}

pub(crate) fn opt_zp<T: AsRef<CStr>>(s: &Option<T>) -> *const xmlChar {
    s.as_ref().map_or(std::ptr::null(), |s| zp(s.as_ref()))
}

/// `attr->children->content`; an attribute without text (where php reads
/// NULL) is empty.
pub(crate) unsafe fn attr_content(attr: Attr) -> &'static [u8] {
    if (*attr).children.is_null() {
        return b"";
    }
    cstr((*(*attr).children).content)
}

/// `node->children && node->children->content`
pub(crate) unsafe fn child_content(node: Node) -> Option<&'static [u8]> {
    if node.is_null() || (*node).children.is_null() || (*(*node).children).content.is_null() {
        return None;
    }
    Some(cstr((*(*node).children).content))
}

/// `attr && attr->children && attr->children->content`
pub(crate) unsafe fn attr_text(attr: Attr) -> Option<&'static [u8]> {
    if attr.is_null() || (*attr).children.is_null() || (*(*attr).children).content.is_null() {
        return None;
    }
    Some(cstr((*(*attr).children).content))
}

/// A document freed when it goes.
pub(crate) struct Doc(pub(crate) *mut XmlDoc);

impl Drop for Doc {
    fn drop(&mut self) {
        unsafe { xmlFreeDoc(self.0) };
    }
}

/// A node without a parent, freed when it goes.
pub(crate) struct Loose(pub(crate) Node);

impl Drop for Loose {
    fn drop(&mut self) {
        unsafe {
            xmlUnlinkNode(self.0);
            xmlFreeNode(self.0);
        }
    }
}

unsafe fn is_blank(str: *const xmlChar) -> bool {
    cstr(str)
        .iter()
        .all(|b| matches!(b, b' ' | 0x9 | 0xa | 0xd))
}

/// removes all empty text, comments and other insignificant nodes.
/// Iterative because recursion overflows the stack on a deep document.
unsafe fn cleanup_xml_node(node: Node) {
    let mut parent = node;
    let mut trav = (*node).children;

    while !trav.is_null() {
        let mut next = (*trav).next;

        if (*trav).type_ == XML_TEXT_NODE {
            if is_blank((*trav).content) {
                xmlUnlinkNode(trav);
                xmlFreeNode(trav);
            }
        } else if (*trav).type_ == XML_DTD_NODE {
            // Attribute-value entity references can share content with the
            // DTD. Keep it alive until the document itself is freed.
        } else if (*trav).type_ != XML_ELEMENT_NODE && (*trav).type_ != XML_CDATA_SECTION_NODE {
            xmlUnlinkNode(trav);
            xmlFreeNode(trav);
        } else if !(*trav).children.is_null() {
            parent = trav;
            trav = (*trav).children;
            continue;
        }

        while next.is_null() {
            if parent == node {
                return;
            }
            next = (*parent).next;
            parent = (*parent).parent;
        }
        trav = next;
    }
}

/// libxml2 before 2.13 has no limit of its own with XML_PARSE_HUGE.
unsafe fn is_nesting_too_deep(node: Node) -> bool {
    let mut trav = (*node).children;
    let mut depth = 0u32;

    while !trav.is_null() {
        // An entity reference borrows its declaration as child list, and
        // that declaration hangs off the DTD, so descending leaves the
        // document.
        if !(*trav).children.is_null()
            && (*trav).type_ != XML_ENTITY_REF_NODE
            && (*trav).type_ != XML_DTD_NODE
        {
            depth += 1;
            if depth > SOAP_MAX_XML_DEPTH {
                return true;
            }
            trav = (*trav).children;
            continue;
        }
        while (*trav).next.is_null() {
            trav = (*trav).parent;
            if trav == node {
                return false;
            }
            depth -= 1;
        }
        trav = (*trav).next;
    }
    false
}

/// Consumes `ctxt`.
unsafe fn soap_xml_parse_ex(ctxt: Ctxt) -> *mut XmlDoc {
    if ctxt.is_null() {
        return std::ptr::null_mut();
    }
    let old = swap_entity_loader_disabled(true);
    let ret = rhp_soap_xmlParse_ex(ctxt);
    swap_entity_loader_disabled(old);
    ret
}

pub(crate) fn soap_xml_parse_file(
    host: &mut dyn Host,
    filename: &CStr,
) -> Result<Option<Doc>, Thrown> {
    let old = host.ini_set(b"allow_url_fopen", b"1".to_vec());
    let fname = super::running(host);
    let (ctxt, thrown) = ffi::with_host_keep(host, &fname, || unsafe {
        xmlCreateFileParserCtxt(filename.as_ptr())
    });
    if let Some(old) = old {
        host.ini_set(b"allow_url_fopen", old);
    }
    let (ret, thrown2) = ffi::with_host_keep(host, &fname, || unsafe { soap_xml_parse_ex(ctxt) });
    let ret = (!ret.is_null()).then(|| Doc(ret));
    if let Some(t) = thrown.or(thrown2) {
        return Err(t);
    }
    let Some(ret) = ret else { return Ok(None) };
    unsafe {
        if rhp_soap_libxml_version() < 21300 && is_nesting_too_deep(ret.0.cast()) {
            // php_sdl.c reports xmlGetLastError() as the reason, and libxml2
            // did not fail here, so drop the error an earlier parse left
            // behind.
            xmlResetLastError();
            return Ok(None);
        }
        cleanup_xml_node(ret.0.cast());
    }
    Ok(Some(ret))
}

pub(crate) fn soap_xml_parse_memory(
    host: &mut dyn Host,
    buf: &[u8],
) -> Result<Option<Doc>, Thrown> {
    let Ok(len) = i32::try_from(buf.len()) else {
        return Ok(None);
    };
    let fname = super::running(host);
    let (ret, thrown) = ffi::with_host_keep(host, &fname, || unsafe {
        soap_xml_parse_ex(xmlCreateMemoryParserCtxt(mem_ptr(buf), len))
    });
    let ret = (!ret.is_null()).then(|| Doc(ret));
    if let Some(t) = thrown {
        return Err(t);
    }
    Ok(ret.filter(|d| unsafe {
        rhp_soap_libxml_version() >= 21300 || !is_nesting_too_deep(d.0.cast())
    }))
}

pub(crate) unsafe fn node_find_ns(node: Node) -> *mut XmlNs {
    if !(*node).ns.is_null() {
        (*node).ns
    } else {
        xmlSearchNs((*node).doc, node, std::ptr::null())
    }
}

pub(crate) unsafe fn attr_is_equal_ex(node: Attr, name: &[u8], ns: Option<&[u8]>) -> bool {
    if (*node).name.is_null() || cstr((*node).name) != name {
        return false;
    }
    let ns_ptr = (*node).ns;
    match ns {
        Some(ns) => !ns_ptr.is_null() && cstr((*ns_ptr).href) == ns,
        None => ns_ptr.is_null(),
    }
}

/// `attr_is_equal`
pub(crate) unsafe fn attr_is_equal(node: Attr, name: &[u8]) -> bool {
    attr_is_equal_ex(node, name, None)
}

pub(crate) unsafe fn node_is_equal_ex(node: Node, name: Option<&[u8]>, ns: Option<&[u8]>) -> bool {
    // A DTD node can carry the same name but is not an xmlNode.
    if (*node).type_ != XML_ELEMENT_NODE {
        return false;
    }
    if name.is_some_and(|name| (*node).name.is_null() || cstr((*node).name) != name) {
        return false;
    }
    match ns {
        Some(ns) => {
            let ns_ptr = node_find_ns(node);
            !ns_ptr.is_null() && cstr((*ns_ptr).href) == ns
        }
        None => true,
    }
}

/// `node_is_equal`
pub(crate) unsafe fn node_is_equal(node: Node, name: &[u8]) -> bool {
    node_is_equal_ex(node, Some(name), None)
}

pub(crate) unsafe fn node_is_equal_ex_one_of(
    node: Node,
    name: &[u8],
    namespaces: &[&[u8]],
) -> bool {
    if (*node).name.is_null() || cstr((*node).name) != name {
        return false;
    }
    let ns_ptr = node_find_ns(node);
    !ns_ptr.is_null() && namespaces.contains(&cstr((*ns_ptr).href))
}

pub(crate) unsafe fn get_attribute_any_ns(mut node: Attr, name: &[u8]) -> Attr {
    while !node.is_null() {
        if !(*node).name.is_null() && cstr((*node).name) == name {
            return node;
        }
        node = (*node).next;
    }
    std::ptr::null_mut()
}

/// Finds an attribute by name and namespace. Without `ns` the attribute must
/// not be in any namespace.
pub(crate) unsafe fn get_attribute_ex(mut node: Attr, name: &[u8], ns: Option<&[u8]>) -> Attr {
    while !node.is_null() {
        if attr_is_equal_ex(node, name, ns) {
            return node;
        }
        node = (*node).next;
    }
    std::ptr::null_mut()
}

/// `get_attribute`
pub(crate) unsafe fn get_attribute(node: Attr, name: &[u8]) -> Attr {
    get_attribute_ex(node, name, None)
}

pub(crate) unsafe fn get_node_ex(mut node: Node, name: &[u8], ns: Option<&[u8]>) -> Node {
    while !node.is_null() {
        if node_is_equal_ex(node, Some(name), ns) {
            return node;
        }
        node = (*node).next;
    }
    std::ptr::null_mut()
}

/// `get_node`
pub(crate) unsafe fn get_node(node: Node, name: &[u8]) -> Node {
    get_node_ex(node, name, None)
}

pub(crate) unsafe fn get_node_with_attribute_ex(
    mut node: Node,
    name: Option<&[u8]>,
    name_ns: Option<&[u8]>,
    attribute: &[u8],
    value: &[u8],
    attr_ns: Option<&[u8]>,
) -> Node {
    while !node.is_null() {
        if let Some(name) = name {
            node = get_node_ex(node, name, name_ns);
            if node.is_null() {
                return node;
            }
        } else if (*node).type_ != XML_ELEMENT_NODE {
            node = (*node).next;
            continue;
        }
        let attr = get_attribute_ex((*node).properties, attribute, attr_ns);
        if !attr.is_null() && attr_content(attr) == value {
            return node;
        }
        node = (*node).next;
    }
    std::ptr::null_mut()
}

pub(crate) unsafe fn get_node_with_attribute_recursive_ex(
    mut node: Node,
    name: Option<&[u8]>,
    name_ns: Option<&[u8]>,
    attribute: &[u8],
    value: &[u8],
    attr_ns: Option<&[u8]>,
) -> Node {
    let mut depth = 0u32;

    while !node.is_null() {
        if node_is_equal_ex(node, name, name_ns) {
            let attr = get_attribute_ex((*node).properties, attribute, attr_ns);
            if !attr.is_null() && attr_content(attr) == value {
                return node;
            }
        }
        if !(*node).children.is_null()
            && (*node).type_ != XML_ENTITY_REF_NODE
            && (*node).type_ != XML_DTD_NODE
        {
            node = (*node).children;
            depth += 1;
            continue;
        }
        while (*node).next.is_null() {
            if depth == 0 {
                return std::ptr::null_mut();
            }
            node = (*node).parent;
            depth -= 1;
        }
        node = (*node).next;
    }
    std::ptr::null_mut()
}

/// A QName's (local part, prefix). A name that begins with the colon has no
/// prefix.
pub(crate) fn parse_namespace(inval: &[u8]) -> (CString, Option<CString>) {
    match inval.iter().rposition(|&b| b == b':') {
        Some(p) if p != 0 => (z(&inval[p + 1..]), Some(z(&inval[..p]))),
        _ => (z(inval), None),
    }
}

/// The namespace `prefix` stands for at `node`.
pub(crate) unsafe fn search_ns(node: Node, prefix: &Option<CString>) -> *mut XmlNs {
    xmlSearchNs((*node).doc, node, opt_zp(prefix))
}
