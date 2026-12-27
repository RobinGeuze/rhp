//! libtidy's API (tidy.h, tidybuffio.h), of the statically linked library.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

pub(super) type TidyDoc = *const c_void;
pub(super) type TidyOption = *const c_void;
pub(super) type TidyNode = *const c_void;
pub(super) type TidyAttr = *const c_void;
pub(super) type TidyIterator = *const c_void;
pub(super) type TidyOptionId = c_uint;
/// `Bool` of tidyplatform.h, an enum.
pub(super) type Bool = c_uint;

/// `struct _TidyBuffer`
#[repr(C)]
pub(super) struct TidyBuffer {
    pub(super) allocator: *mut c_void,
    pub(super) bp: *mut u8,
    pub(super) size: c_uint,
    pub(super) allocated: c_uint,
    pub(super) next: c_uint,
}

// TidyOptionType
pub(super) const TIDY_STRING: c_uint = 0;
pub(super) const TIDY_INTEGER: c_uint = 1;
/// `TidyInternalCategory`, a member of an enum (the test below checks it).
pub(super) const TIDY_INTERNAL_CATEGORY: c_uint = 312;

// TidyNodeType
pub(super) const NODE_ROOT: c_uint = 0;
pub(super) const NODE_DOCTYPE: c_uint = 1;
pub(super) const NODE_COMMENT: c_uint = 2;
pub(super) const NODE_TEXT: c_uint = 4;
pub(super) const NODE_START: c_uint = 5;
pub(super) const NODE_END: c_uint = 6;
pub(super) const NODE_START_END: c_uint = 7;
pub(super) const NODE_ASP: c_uint = 10;
pub(super) const NODE_JSTE: c_uint = 11;
pub(super) const NODE_PHP: c_uint = 12;

extern "C" {
    pub(super) fn tidyCreate() -> TidyDoc;
    pub(super) fn tidyRelease(doc: TidyDoc);
    pub(super) fn tidyReleaseDate() -> *const c_char;
    pub(super) fn tidyLibraryVersion() -> *const c_char;
    pub(super) fn tidyStatus(doc: TidyDoc) -> c_int;
    pub(super) fn tidyDetectedHtmlVersion(doc: TidyDoc) -> c_int;
    pub(super) fn tidyDetectedXhtml(doc: TidyDoc) -> Bool;
    pub(super) fn tidyDetectedGenericXml(doc: TidyDoc) -> Bool;
    pub(super) fn tidyErrorCount(doc: TidyDoc) -> c_uint;
    pub(super) fn tidyWarningCount(doc: TidyDoc) -> c_uint;
    pub(super) fn tidyAccessWarningCount(doc: TidyDoc) -> c_uint;
    pub(super) fn tidyConfigErrorCount(doc: TidyDoc) -> c_uint;
    pub(super) fn tidyLoadConfig(doc: TidyDoc, file: *const c_char) -> c_int;
    pub(super) fn tidySetCharEncoding(doc: TidyDoc, name: *const c_char) -> c_int;
    pub(super) fn tidyOptGetIdForName(name: *const c_char) -> TidyOptionId;
    pub(super) fn tidyGetOptionList(doc: TidyDoc) -> TidyIterator;
    pub(super) fn tidyGetNextOption(doc: TidyDoc, pos: *mut TidyIterator) -> TidyOption;
    pub(super) fn tidyGetOptionByName(doc: TidyDoc, name: *const c_char) -> TidyOption;
    pub(super) fn tidyOptGetId(opt: TidyOption) -> TidyOptionId;
    pub(super) fn tidyOptGetName(opt: TidyOption) -> *const c_char;
    pub(super) fn tidyOptGetType(opt: TidyOption) -> c_uint;
    pub(super) fn tidyOptGetCategory(opt: TidyOption) -> c_uint;
    pub(super) fn tidyOptGetValue(doc: TidyDoc, id: TidyOptionId) -> *const c_char;
    pub(super) fn tidyOptSetValue(doc: TidyDoc, id: TidyOptionId, val: *const c_char) -> Bool;
    pub(super) fn tidyOptGetInt(doc: TidyDoc, id: TidyOptionId) -> c_ulong;
    pub(super) fn tidyOptSetInt(doc: TidyDoc, id: TidyOptionId, val: c_ulong) -> Bool;
    pub(super) fn tidyOptGetBool(doc: TidyDoc, id: TidyOptionId) -> Bool;
    pub(super) fn tidyOptSetBool(doc: TidyDoc, id: TidyOptionId, val: Bool) -> Bool;
    pub(super) fn tidyOptGetDoc(doc: TidyDoc, opt: TidyOption) -> *const c_char;
    pub(super) fn tidySetErrorBuffer(doc: TidyDoc, buf: *mut TidyBuffer) -> c_int;
    pub(super) fn tidyParseBuffer(doc: TidyDoc, buf: *mut TidyBuffer) -> c_int;
    pub(super) fn tidyCleanAndRepair(doc: TidyDoc) -> c_int;
    pub(super) fn tidyRunDiagnostics(doc: TidyDoc) -> c_int;
    pub(super) fn tidySaveBuffer(doc: TidyDoc, buf: *mut TidyBuffer) -> c_int;
    pub(super) fn tidyGetRoot(doc: TidyDoc) -> TidyNode;
    pub(super) fn tidyGetHtml(doc: TidyDoc) -> TidyNode;
    pub(super) fn tidyGetHead(doc: TidyDoc) -> TidyNode;
    pub(super) fn tidyGetBody(doc: TidyDoc) -> TidyNode;
    pub(super) fn tidyGetParent(node: TidyNode) -> TidyNode;
    pub(super) fn tidyGetChild(node: TidyNode) -> TidyNode;
    pub(super) fn tidyGetNext(node: TidyNode) -> TidyNode;
    pub(super) fn tidyGetPrev(node: TidyNode) -> TidyNode;
    pub(super) fn tidyAttrFirst(node: TidyNode) -> TidyAttr;
    pub(super) fn tidyAttrNext(attr: TidyAttr) -> TidyAttr;
    pub(super) fn tidyAttrName(attr: TidyAttr) -> *const c_char;
    pub(super) fn tidyAttrValue(attr: TidyAttr) -> *const c_char;
    pub(super) fn tidyNodeGetType(node: TidyNode) -> c_uint;
    pub(super) fn tidyNodeGetName(node: TidyNode) -> *const c_char;
    pub(super) fn tidyNodeIsProp(doc: TidyDoc, node: TidyNode) -> Bool;
    pub(super) fn tidyNodeGetText(doc: TidyDoc, node: TidyNode, buf: *mut TidyBuffer) -> Bool;
    pub(super) fn tidyNodeGetId(node: TidyNode) -> c_uint;
    pub(super) fn tidyNodeLine(node: TidyNode) -> c_uint;
    pub(super) fn tidyNodeColumn(node: TidyNode) -> c_uint;
    pub(super) fn tidyBufInit(buf: *mut TidyBuffer);
    pub(super) fn tidyBufFree(buf: *mut TidyBuffer);
    pub(super) fn tidyBufAttach(buf: *mut TidyBuffer, bp: *mut u8, size: c_uint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_values_are_those_of_the_library() {
        unsafe {
            let doc = tidyCreate();
            let opt = |name: &std::ffi::CStr| tidyGetOptionByName(doc, name.as_ptr());
            let internal = opt(c"doctype-mode");
            assert_eq!(tidyOptGetCategory(internal), TIDY_INTERNAL_CATEGORY);
            assert_ne!(tidyOptGetCategory(opt(c"indent")), TIDY_INTERNAL_CATEGORY);
            assert_eq!(tidyOptGetType(opt(c"alt-text")), TIDY_STRING);
            assert_eq!(tidyOptGetType(opt(c"indent")), TIDY_INTEGER);
            tidyRelease(doc);
        }
    }
}
