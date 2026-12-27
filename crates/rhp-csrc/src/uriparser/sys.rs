//! uriparser's structs and functions, as `uriparser/Uri.h` declares them for
//! `char` (`A`). `tests.rs` checks the layout against the C compiler's.

use std::ffi::{c_char, c_int, c_uint, c_void};

pub const URI_SUCCESS: c_int = 0;
pub const URI_TRUE: c_int = 1;
pub const URI_ERROR_SYNTAX: c_int = 1;
pub const URI_ERROR_MALLOC: c_int = 3;
pub const URI_ERROR_ADDBASE_REL_BASE: c_int = 5;
pub const URI_ERROR_SETUSERINFO_HOST_NOT_SET: c_int = 12;
pub const URI_ERROR_SETPORT_HOST_NOT_SET: c_int = 13;
pub const URI_ERROR_SETHOST_USERINFO_SET: c_int = 14;
pub const URI_ERROR_SETHOST_PORT_SET: c_int = 15;

/// `URI_NORMALIZED`: nothing to normalize.
pub const URI_NORMALIZED: c_uint = 0;
/// `URI_RESOLVE_STRICTLY`.
pub const URI_RESOLVE_STRICTLY: c_int = 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UriTextRangeA {
    pub first: *const c_char,
    pub after_last: *const c_char,
}

#[repr(C)]
pub struct UriPathSegmentA {
    pub text: UriTextRangeA,
    pub next: *mut UriPathSegmentA,
    pub reserved: *mut c_void,
}

#[repr(C)]
pub struct UriHostDataA {
    pub ip4: *mut c_void,
    pub ip6: *mut c_void,
    pub ip_future: UriTextRangeA,
}

#[repr(C)]
pub struct UriUriA {
    pub scheme: UriTextRangeA,
    pub user_info: UriTextRangeA,
    pub host_text: UriTextRangeA,
    pub host_data: UriHostDataA,
    pub port_text: UriTextRangeA,
    pub path_head: *mut UriPathSegmentA,
    pub path_tail: *mut UriPathSegmentA,
    pub query: UriTextRangeA,
    pub fragment: UriTextRangeA,
    pub absolute_path: c_int,
    pub owner: c_int,
    pub reserved: *mut c_void,
}

#[repr(C)]
pub struct UriMemoryManager {
    pub malloc: unsafe extern "C" fn(*mut UriMemoryManager, usize) -> *mut c_void,
    pub calloc: unsafe extern "C" fn(*mut UriMemoryManager, usize, usize) -> *mut c_void,
    pub realloc: unsafe extern "C" fn(*mut UriMemoryManager, *mut c_void, usize) -> *mut c_void,
    pub reallocarray:
        unsafe extern "C" fn(*mut UriMemoryManager, *mut c_void, usize, usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut UriMemoryManager, *mut c_void),
    pub user_data: *mut c_void,
}

/// `uriSet…MmA`: the new text of a component, or NULLs to remove it.
pub type SetFn = unsafe extern "C" fn(
    *mut UriUriA,
    *const c_char,
    *const c_char,
    *mut UriMemoryManager,
) -> c_int;

// glue/prefix_uriparser.h gives the C symbols an rhp_ prefix.
extern "C" {
    #[link_name = "rhp_uriParseSingleUriExMmA"]
    pub fn uriParseSingleUriExMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        error_pos: *mut *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriFreeUriMembersMmA"]
    pub fn uriFreeUriMembersMmA(uri: *mut UriUriA, memory: *mut UriMemoryManager) -> c_int;
    #[link_name = "rhp_uriAddBaseUriExMmA"]
    pub fn uriAddBaseUriExMmA(
        absolute_dest: *mut UriUriA,
        relative_source: *const UriUriA,
        absolute_base: *const UriUriA,
        options: c_int,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriCopyUriMmA"]
    pub fn uriCopyUriMmA(
        dest: *mut UriUriA,
        source: *const UriUriA,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriNormalizeSyntaxMaskRequiredExA"]
    pub fn uriNormalizeSyntaxMaskRequiredExA(uri: *const UriUriA, mask: *mut c_uint) -> c_int;
    #[link_name = "rhp_uriNormalizeSyntaxExMmA"]
    pub fn uriNormalizeSyntaxExMmA(
        uri: *mut UriUriA,
        mask: c_uint,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriMakeOwnerMmA"]
    pub fn uriMakeOwnerMmA(uri: *mut UriUriA, memory: *mut UriMemoryManager) -> c_int;
    #[link_name = "rhp_uriToStringCharsRequiredA"]
    pub fn uriToStringCharsRequiredA(uri: *const UriUriA, chars: *mut c_int) -> c_int;
    #[link_name = "rhp_uriToStringA"]
    pub fn uriToStringA(
        dest: *mut c_char,
        uri: *const UriUriA,
        max_chars: c_int,
        chars_written: *mut c_int,
    ) -> c_int;
    #[link_name = "rhp_uriHasHostA"]
    pub fn uriHasHostA(uri: *const UriUriA) -> c_int;

    #[link_name = "rhp_uriSetSchemeMmA"]
    pub fn uriSetSchemeMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriSetUserInfoMmA"]
    pub fn uriSetUserInfoMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriSetHostAutoMmA"]
    pub fn uriSetHostAutoMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriSetPortTextMmA"]
    pub fn uriSetPortTextMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriSetPathMmA"]
    pub fn uriSetPathMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriSetQueryMmA"]
    pub fn uriSetQueryMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriSetFragmentMmA"]
    pub fn uriSetFragmentMmA(
        uri: *mut UriUriA,
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;

    #[link_name = "rhp_uriIsWellFormedSchemeA"]
    pub fn uriIsWellFormedSchemeA(first: *const c_char, after_last: *const c_char) -> c_int;
    #[link_name = "rhp_uriIsWellFormedUserInfoA"]
    pub fn uriIsWellFormedUserInfoA(first: *const c_char, after_last: *const c_char) -> c_int;
    #[link_name = "rhp_uriIsWellFormedHostIp4A"]
    pub fn uriIsWellFormedHostIp4A(first: *const c_char, after_last: *const c_char) -> c_int;
    #[link_name = "rhp_uriIsWellFormedHostIp6MmA"]
    pub fn uriIsWellFormedHostIp6MmA(
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriIsWellFormedHostIpFutureMmA"]
    pub fn uriIsWellFormedHostIpFutureMmA(
        first: *const c_char,
        after_last: *const c_char,
        memory: *mut UriMemoryManager,
    ) -> c_int;
    #[link_name = "rhp_uriIsWellFormedHostRegNameA"]
    pub fn uriIsWellFormedHostRegNameA(first: *const c_char, after_last: *const c_char) -> c_int;
    #[link_name = "rhp_uriIsWellFormedPortA"]
    pub fn uriIsWellFormedPortA(first: *const c_char, after_last: *const c_char) -> c_int;
    #[link_name = "rhp_uriIsWellFormedPathA"]
    pub fn uriIsWellFormedPathA(
        first: *const c_char,
        after_last: *const c_char,
        has_host: c_int,
    ) -> c_int;
    #[link_name = "rhp_uriIsWellFormedQueryA"]
    pub fn uriIsWellFormedQueryA(first: *const c_char, after_last: *const c_char) -> c_int;
    #[link_name = "rhp_uriIsWellFormedFragmentA"]
    pub fn uriIsWellFormedFragmentA(first: *const c_char, after_last: *const c_char) -> c_int;

    #[link_name = "rhp_uriBaseRuntimeVersionA"]
    pub fn uriBaseRuntimeVersionA() -> *const c_char;
    /// glue/uriparser.c: the size and offsets of the structs above
    /// and the error codes, for `tests.rs`.
    pub fn rhp_uriparser_layout(out: *mut usize);
}
