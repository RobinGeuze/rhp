//! uriparser, which ext/uri bundles for RFC 3986 URIs: an owned
//! [`Uri`] over `UriUriA` with the calls uri_parser_rfc3986.c makes.
//!
//! A `UriUriA` is a set of pointers into text. While it is being parsed or
//! resolved that text is the caller's; [`Uri`] exists only once
//! `uriMakeOwnerMmA` (or a copy) gave it text of its own, so every slice
//! borrowed from a [`Uri`] lives as long as the `Uri`.
//!
//! uriparser allocates through [`MM`], php's fallible memory manager: past
//! `memory_limit` an allocation is NULL and the crossing is recorded
//! (`rhp_values::mem::has_oom`), and the call returns
//! [`sys::URI_ERROR_MALLOC`].

pub mod sys;

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};

use crate::{rhp_csrc_efree, rhp_csrc_safe_ferealloc};
use sys::{UriMemoryManager, UriTextRangeA, UriUriA};

/// `URI_VER_ANSI`, the version phpinfo() shows.
pub fn version() -> &'static str {
    // SAFETY: a static NUL-terminated string.
    let v = unsafe { CStr::from_ptr(sys::uriBaseRuntimeVersionA()) };
    v.to_str().unwrap_or("")
}

// --- php_uri_parser_rfc3986_memory_manager --------------------------------------

unsafe extern "C" fn mm_malloc(_: *mut UriMemoryManager, size: usize) -> *mut c_void {
    // SAFETY: NULL is a new block.
    unsafe { rhp_csrc_safe_ferealloc(std::ptr::null_mut(), 1, size, 0) }
}

unsafe extern "C" fn mm_calloc(_: *mut UriMemoryManager, nmemb: usize, size: usize) -> *mut c_void {
    // SAFETY: a new block of nmemb * size bytes (the product did not
    // overflow, or it is NULL).
    unsafe {
        let p = rhp_csrc_safe_ferealloc(std::ptr::null_mut(), nmemb, size, 0);
        if !p.is_null() {
            std::ptr::write_bytes(p as *mut u8, 0, nmemb * size);
        }
        p
    }
}

unsafe extern "C" fn mm_realloc(
    _: *mut UriMemoryManager,
    ptr: *mut c_void,
    size: usize,
) -> *mut c_void {
    // SAFETY: uriparser passes NULL or a live block of this manager.
    unsafe { rhp_csrc_safe_ferealloc(ptr, 1, size, 0) }
}

unsafe extern "C" fn mm_reallocarray(
    _: *mut UriMemoryManager,
    ptr: *mut c_void,
    nmemb: usize,
    size: usize,
) -> *mut c_void {
    // SAFETY: as mm_realloc.
    unsafe { rhp_csrc_safe_ferealloc(ptr, nmemb, size, 0) }
}

unsafe extern "C" fn mm_free(_: *mut UriMemoryManager, ptr: *mut c_void) {
    // SAFETY: as mm_realloc; the block is not used again.
    unsafe { rhp_csrc_efree(ptr) }
}

/// The manager's address, for uriparser, which takes it as non-const and
/// does not write to it.
fn mm() -> *mut UriMemoryManager {
    struct Shared(UriMemoryManager);
    // SAFETY: functions and a NULL, never written.
    unsafe impl Sync for Shared {}
    static MM: Shared = Shared(UriMemoryManager {
        malloc: mm_malloc,
        calloc: mm_calloc,
        realloc: mm_realloc,
        reallocarray: mm_reallocarray,
        free: mm_free,
        user_data: std::ptr::null_mut(),
    });
    &raw const MM.0 as *mut UriMemoryManager
}

// --- text ranges ----------------------------------------------------------------

const NO_RANGE: UriTextRangeA = UriTextRangeA {
    first: std::ptr::null(),
    after_last: std::ptr::null(),
};

/// `text` as uriparser's `first` and `afterLast`.
fn range(text: &[u8]) -> (*const c_char, *const c_char) {
    let r = text.as_ptr_range();
    (r.start as *const c_char, r.end as *const c_char)
}

/// The text of a range; `None` when the component is absent
/// (`has_text_range`).
///
/// # Safety
///
/// The range is NULL or points at text that lives for `'a`.
unsafe fn text<'a>(r: &UriTextRangeA) -> Option<&'a [u8]> {
    if r.first.is_null() || r.after_last.is_null() {
        return None;
    }
    // SAFETY: both ends are of one text, in order.
    unsafe {
        let len = r.after_last.offset_from(r.first);
        Some(std::slice::from_raw_parts(
            r.first as *const u8,
            usize::try_from(len).unwrap_or(0),
        ))
    }
}

// --- the URI --------------------------------------------------------------------

/// The components [`Uri::set`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Scheme,
    UserInfo,
    Host,
    Port,
    Path,
    Query,
    Fragment,
}

/// What the host is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKind {
    Ip4,
    Ip6,
    IpFuture,
    RegName,
}

/// What [`Uri::parse`] failed at, with uriparser's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    Parse(c_int),
    AddBase(c_int),
    MakeOwner(c_int),
}

/// A `UriUriA` that may still point into text it does not own. It frees
/// its members, never that text.
struct Raw(UriUriA);

impl Raw {
    fn new() -> Raw {
        Raw(UriUriA {
            scheme: NO_RANGE,
            user_info: NO_RANGE,
            host_text: NO_RANGE,
            host_data: sys::UriHostDataA {
                ip4: std::ptr::null_mut(),
                ip6: std::ptr::null_mut(),
                ip_future: NO_RANGE,
            },
            port_text: NO_RANGE,
            path_head: std::ptr::null_mut(),
            path_tail: std::ptr::null_mut(),
            query: NO_RANGE,
            fragment: NO_RANGE,
            absolute_path: 0,
            owner: 0,
            reserved: std::ptr::null_mut(),
        })
    }

    /// `uriAddBaseUriExMmA`: this reference against `base`. The result
    /// points into the text of both.
    fn add_base(&self, base: &Uri) -> Result<Raw, c_int> {
        let mut out = Raw::new();
        // SAFETY: three distinct, initialised URIs.
        let code = unsafe {
            sys::uriAddBaseUriExMmA(
                &mut out.0,
                &self.0,
                &base.0 .0,
                sys::URI_RESOLVE_STRICTLY,
                mm(),
            )
        };
        ok(code).map(|()| out)
    }

    /// `uriMakeOwnerMmA`: copies the text it points into.
    fn make_owner(mut self) -> Result<Uri, c_int> {
        // SAFETY: an initialised URI whose text is alive (the callers').
        ok(unsafe { sys::uriMakeOwnerMmA(&mut self.0, mm()) })?;
        Ok(Uri(self))
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: initialised (a failed call leaves it freeable), and not
        // used again.
        unsafe { sys::uriFreeUriMembersMmA(&mut self.0, mm()) };
    }
}

fn ok(code: c_int) -> Result<(), c_int> {
    if code == sys::URI_SUCCESS {
        Ok(())
    } else {
        Err(code)
    }
}

/// An RFC 3986 URI reference that owns its text.
pub struct Uri(Raw);

impl Default for Uri {
    /// The empty reference.
    fn default() -> Uri {
        Uri(Raw::new())
    }
}

impl Uri {
    /// Parses `uri` and, with a base, resolves it against that.
    pub fn parse(uri: &[u8], base: Option<&Uri>) -> Result<Uri, ParseError> {
        let (first, after_last) = range(uri);
        let mut parsed = Raw::new();
        // SAFETY: `uri` outlives `parsed`, which does not leave this
        // function before make_owner.
        ok(unsafe {
            sys::uriParseSingleUriExMmA(
                &mut parsed.0,
                first,
                after_last,
                std::ptr::null_mut(),
                mm(),
            )
        })
        .map_err(ParseError::Parse)?;
        if let Some(base) = base {
            parsed = parsed.add_base(base).map_err(ParseError::AddBase)?;
        }
        parsed.make_owner().map_err(ParseError::MakeOwner)
    }

    /// This reference resolved against `base`.
    pub fn resolve(&self, base: &Uri) -> Result<Uri, ParseError> {
        let r = self.0.add_base(base).map_err(ParseError::AddBase)?;
        r.make_owner().map_err(ParseError::MakeOwner)
    }

    /// `uriCopyUriMmA`; the code of a failed allocation.
    pub fn try_clone(&self) -> Result<Uri, c_int> {
        let mut out = Raw::new();
        // SAFETY: two distinct, initialised URIs; the copy owns its text.
        ok(unsafe { sys::uriCopyUriMmA(&mut out.0, &self.0 .0, mm()) })?;
        Ok(Uri(out))
    }

    /// The normalized URI, or `None` when this one is normalized already.
    pub fn normalized(&self) -> Result<Option<Uri>, c_int> {
        let mut mask: c_uint = 0;
        // SAFETY: an initialised URI.
        ok(unsafe { sys::uriNormalizeSyntaxMaskRequiredExA(&self.0 .0, &mut mask) })?;
        if mask == sys::URI_NORMALIZED {
            return Ok(None);
        }
        let mut out = self.try_clone()?;
        // SAFETY: as above.
        ok(unsafe { sys::uriNormalizeSyntaxExMmA(&mut out.0 .0, mask, mm()) })?;
        Ok(Some(out))
    }

    pub fn scheme(&self) -> Option<&[u8]> {
        // SAFETY (here and below): the text is the URI's own.
        unsafe { text(&self.0 .0.scheme) }
    }

    pub fn user_info(&self) -> Option<&[u8]> {
        unsafe { text(&self.0 .0.user_info) }
    }

    /// The host without the brackets of an IP literal.
    pub fn host_text(&self) -> Option<&[u8]> {
        unsafe { text(&self.0 .0.host_text) }
    }

    /// `None` without a host.
    pub fn host_kind(&self) -> Option<HostKind> {
        self.host_text()?;
        let data = &self.0 .0.host_data;
        Some(if !data.ip4.is_null() {
            HostKind::Ip4
        } else if !data.ip6.is_null() {
            HostKind::Ip6
        } else if !data.ip_future.first.is_null() {
            HostKind::IpFuture
        } else {
            HostKind::RegName
        })
    }

    pub fn port_text(&self) -> Option<&[u8]> {
        unsafe { text(&self.0 .0.port_text) }
    }

    pub fn query(&self) -> Option<&[u8]> {
        unsafe { text(&self.0 .0.query) }
    }

    pub fn fragment(&self) -> Option<&[u8]> {
        unsafe { text(&self.0 .0.fragment) }
    }

    /// `absolutePath`: the path starts with a slash and there is no host.
    pub fn absolute_path(&self) -> bool {
        self.0 .0.absolute_path != 0
    }

    /// `uriHasHostA`.
    pub fn has_host(&self) -> bool {
        // SAFETY: an initialised URI.
        unsafe { sys::uriHasHostA(&self.0 .0) == sys::URI_TRUE }
    }

    /// The path's segments, without the slashes.
    pub fn path_segments(&self) -> impl Iterator<Item = &[u8]> {
        let mut next = self.0 .0.path_head;
        std::iter::from_fn(move || {
            // SAFETY: NULL or a node of this URI's list.
            let segment = unsafe { next.as_ref() }?;
            next = segment.next;
            // SAFETY: the text is the URI's own.
            Some(unsafe { text(&segment.text) }.unwrap_or_default())
        })
    }

    /// `uriSet…MmA`: `value`, or no such component. On an error the URI is
    /// still valid.
    pub fn set(&mut self, component: Component, value: Option<&[u8]>) -> Result<(), c_int> {
        let set: sys::SetFn = match component {
            Component::Scheme => sys::uriSetSchemeMmA,
            Component::UserInfo => sys::uriSetUserInfoMmA,
            Component::Host => sys::uriSetHostAutoMmA,
            Component::Port => sys::uriSetPortTextMmA,
            Component::Path => sys::uriSetPathMmA,
            Component::Query => sys::uriSetQueryMmA,
            Component::Fragment => sys::uriSetFragmentMmA,
        };
        let (first, after_last) = value.map_or((std::ptr::null(), std::ptr::null()), range);
        // SAFETY: an initialised URI; `value` is copied before the call
        // returns.
        ok(unsafe { set(&mut self.0 .0, first, after_last, mm()) })
    }

    /// `uriToStringA`; `None` when the text is longer than an int counts.
    pub fn recompose(&self) -> Option<Vec<u8>> {
        let mut len: c_int = 0;
        // SAFETY: an initialised URI.
        ok(unsafe { sys::uriToStringCharsRequiredA(&self.0 .0, &mut len) }).ok()?;
        // With the NUL.
        let size = len.checked_add(1)?;
        let mut out = vec![0u8; usize::try_from(size).ok()?];
        // SAFETY: `out` holds `size` bytes.
        ok(unsafe {
            sys::uriToStringA(
                out.as_mut_ptr() as *mut c_char,
                &self.0 .0,
                size,
                std::ptr::null_mut(),
            )
        })
        .ok()?;
        out.pop();
        Some(out)
    }
}

// --- well-formedness ------------------------------------------------------------

/// `uriIsWellFormed…A` of the text of one component. A path is checked as
/// one without a host; a host is any of the four kinds, an IP literal in
/// its brackets.
pub fn is_well_formed(component: Component, value: &[u8]) -> bool {
    let (first, after_last) = range(value);
    // SAFETY: a valid range, only read.
    let code = unsafe {
        match component {
            Component::Scheme => sys::uriIsWellFormedSchemeA(first, after_last),
            Component::UserInfo => sys::uriIsWellFormedUserInfoA(first, after_last),
            Component::Host => return is_well_formed_host(value),
            Component::Port => sys::uriIsWellFormedPortA(first, after_last),
            Component::Path => sys::uriIsWellFormedPathA(first, after_last, 0),
            Component::Query => sys::uriIsWellFormedQueryA(first, after_last),
            Component::Fragment => sys::uriIsWellFormedFragmentA(first, after_last),
        }
    };
    code == sys::URI_TRUE
}

/// `php_uri_parser_rfc3986_host_validate`.
fn is_well_formed_host(host: &[u8]) -> bool {
    let (first, after_last) = range(host);
    match host {
        [] => true,
        [b'[', literal @ .., b']'] => {
            let (first, after_last) = range(literal);
            // SAFETY: a valid range, only read.
            let code = unsafe {
                if let [b'v' | b'V', ..] = literal {
                    sys::uriIsWellFormedHostIpFutureMmA(first, after_last, mm())
                } else {
                    sys::uriIsWellFormedHostIp6MmA(first, after_last, mm())
                }
            };
            code == sys::URI_SUCCESS
        }
        [b'[', ..] => false,
        // SAFETY: a valid range, only read.
        _ => unsafe {
            sys::uriIsWellFormedHostIp4A(first, after_last) == sys::URI_TRUE
                || sys::uriIsWellFormedHostRegNameA(first, after_last) == sys::URI_TRUE
        },
    }
}

#[cfg(test)]
mod tests;
