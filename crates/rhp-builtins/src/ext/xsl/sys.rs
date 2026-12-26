//! The libxslt functions ext/xsl calls, and `shim.c`'s accessors. libxslt's
//! structs stay opaque: their fields are read through the shim.

#![allow(non_snake_case, non_camel_case_types)]

use std::ffi::{c_char, c_int, c_longlong, c_void};

use crate::ext::libxml::sys::{xmlXPathParserContext, XmlDoc};

#[repr(C)]
pub struct xsltStylesheet {
    _p: [u8; 0],
    _m: std::marker::PhantomData<(*mut u8, std::marker::PhantomPinned)>,
}

#[repr(C)]
pub struct xsltTransformContext {
    _p: [u8; 0],
    _m: std::marker::PhantomData<(*mut u8, std::marker::PhantomPinned)>,
}

#[repr(C)]
pub struct xsltSecurityPrefs {
    _p: [u8; 0],
    _m: std::marker::PhantomData<(*mut u8, std::marker::PhantomPinned)>,
}

pub type xmlXPathFunction = unsafe extern "C" fn(*mut xmlXPathParserContext, c_int);

extern "C" {
    pub fn xsltParseStylesheetDoc(doc: *mut XmlDoc) -> *mut xsltStylesheet;
    pub fn xsltFreeStylesheet(style: *mut xsltStylesheet);
    pub fn xsltNewTransformContext(
        style: *mut xsltStylesheet,
        doc: *mut XmlDoc,
    ) -> *mut xsltTransformContext;
    pub fn xsltFreeTransformContext(ctxt: *mut xsltTransformContext);
    pub fn xsltApplyStylesheetUser(
        style: *mut xsltStylesheet,
        doc: *mut XmlDoc,
        params: *mut *const c_char,
        output: *const c_char,
        profile: *mut libc::FILE,
        ctxt: *mut xsltTransformContext,
    ) -> *mut XmlDoc;
    pub fn xsltQuoteOneUserParam(
        ctxt: *mut xsltTransformContext,
        name: *const u8,
        value: *const u8,
    ) -> c_int;
    pub fn xsltNewSecurityPrefs() -> *mut xsltSecurityPrefs;
    pub fn xsltFreeSecurityPrefs(sec: *mut xsltSecurityPrefs);
    pub fn xsltRegisterExtFunction(
        ctxt: *mut xsltTransformContext,
        name: *const u8,
        uri: *const u8,
        function: Option<xmlXPathFunction>,
    ) -> c_int;
    pub fn xsltXPathGetTransformContext(
        ctxt: *mut xmlXPathParserContext,
    ) -> *mut xsltTransformContext;
    pub fn xsltSaveResultToFilename(
        uri: *const c_char,
        result: *mut XmlDoc,
        style: *mut xsltStylesheet,
        compression: c_int,
    ) -> c_int;
    pub fn xsltSaveResultToString(
        doc_txt_ptr: *mut *mut u8,
        doc_txt_len: *mut c_int,
        result: *mut XmlDoc,
        style: *mut xsltStylesheet,
    ) -> c_int;

    pub fn rhp_xsl_minit(function_string: xmlXPathFunction, function_object: xmlXPathFunction);
    pub fn rhp_xsl_generic_error(msg: *const c_char);
    pub fn rhp_xsl_libxslt_version() -> c_int;
    pub fn rhp_xsl_libxml_version() -> c_int;
    pub fn rhp_xsl_style_doc(style: *mut xsltStylesheet) -> *mut XmlDoc;
    pub fn rhp_xsl_ctxt_set_private(ctxt: *mut xsltTransformContext, p: *mut c_void);
    pub fn rhp_xsl_ctxt_private(ctxt: *mut xsltTransformContext) -> *mut c_void;
    pub fn rhp_xsl_ctxt_set_limits(
        ctxt: *mut xsltTransformContext,
        xinclude: c_int,
        max_depth: c_int,
        max_vars: c_int,
    );
    pub fn rhp_xsl_ctxt_stop(ctxt: *mut xsltTransformContext);
    pub fn rhp_xsl_keep_stripped(ctxt: *mut xsltTransformContext, doc: *mut XmlDoc);
    pub fn rhp_xsl_main_doc(ctxt: *mut xmlXPathParserContext) -> *mut XmlDoc;
    pub fn rhp_xsl_set_security_prefs(
        ctxt: *mut xsltTransformContext,
        prefs: *mut xsltSecurityPrefs,
        forbid: c_longlong,
    ) -> c_int;
    pub fn rhp_xsl_stylesheet_globals();
}
