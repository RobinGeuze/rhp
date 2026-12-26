//! What ext/soap needs of libxml2 beyond [`crate::ext::libxml::sys`], and
//! `shim.c`'s functions.

#![allow(non_snake_case)]

use crate::ext::libxml::sys::*;
use std::ffi::c_int;

pub const XML_CHAR_ENCODING_UTF8: c_int = 1;

extern "C" {
    pub fn xmlNodeSetName(node: *mut XmlNode, name: *const xmlChar);
    pub fn xmlCopyNode(node: *mut XmlNode, recursive: c_int) -> *mut XmlNode;
    pub fn xmlNodeDump(
        buf: *mut xmlBuffer,
        doc: *mut XmlDoc,
        cur: *mut XmlNode,
        level: c_int,
        format: c_int,
    ) -> c_int;
    pub fn xmlCharEncInFunc(
        handler: *mut xmlCharEncodingHandler,
        out: *mut xmlBuffer,
        in_: *mut xmlBuffer,
    ) -> c_int;
    pub fn xmlCharEncOutFunc(
        handler: *mut xmlCharEncodingHandler,
        out: *mut xmlBuffer,
        in_: *mut xmlBuffer,
    ) -> c_int;
    pub fn xmlBuildURI(uri: *const xmlChar, base: *const xmlChar) -> *mut xmlChar;
    pub fn xmlBufferAdd(buf: *mut xmlBuffer, s: *const xmlChar, len: c_int) -> c_int;
    pub fn xmlCheckUTF8(utf: *const xmlChar) -> c_int;
    pub fn xmlBuildQName(
        ncname: *const xmlChar,
        prefix: *const xmlChar,
        memory: *mut xmlChar,
        len: c_int,
    ) -> *mut xmlChar;
    pub fn xmlNodeSetLang(cur: *mut XmlNode, lang: *const xmlChar);
    pub fn xmlEncodeSpecialChars(doc: *const XmlDoc, input: *const xmlChar) -> *mut xmlChar;
    pub static xmlStringTextNoenc: [xmlChar; 0];

    pub fn rhp_soap_libxml_version() -> c_int;
    pub fn rhp_soap_xmlParse_ex(ctxt: Ctxt) -> *mut XmlDoc;
}
