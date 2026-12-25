//! lexbor's url module, which ext/uri uses for WHATWG URLs: the calls
//! uri_parser_whatwg.c makes, over `glue/lexbor_url.c`.
//!
//! php has one arena, parser and error log per request ([`Arena`]); the
//! URLs' text lives in the arena, so each [`Url`] holds a reference to it.
//! As in php, all URLs of a request share an arena: where an error happened
//! is a pointer that can be into text the arena has taken back (an IPv4
//! host's), and what is there now is what php prints ([`Arena::take_errors`]).
//!
//! lexbor allocates with emalloc: past `memory_limit` the crossing is
//! recorded (`rhp_values::mem::has_oom`).

use std::ffi::{c_char, c_int, c_void};
use std::ptr::NonNull;
use std::rc::Rc;

mod sys {
    use std::ffi::{c_char, c_int, c_uint, c_void};

    /// `rhp_url_arena_t`.
    #[repr(C)]
    pub struct Arena {
        _opaque: [u8; 0],
    }

    /// `lxb_url_t`.
    #[repr(C)]
    pub struct Url {
        _opaque: [u8; 0],
    }

    #[repr(C)]
    pub struct Text {
        pub data: *const u8,
        pub length: usize,
    }

    pub type Write = unsafe extern "C" fn(*const u8, usize, *mut c_void) -> bool;

    extern "C" {
        pub fn strnlen(s: *const c_char, max: usize) -> usize;
        pub fn rhp_url_arena_new() -> *mut Arena;
        pub fn rhp_url_arena_free(a: *mut Arena);
        pub fn rhp_url_log_length(a: *const Arena) -> usize;
        pub fn rhp_url_log_entry(a: *const Arena, i: usize, data: *mut *const u8) -> c_uint;
        pub fn rhp_url_log_clean(a: *mut Arena);
        pub fn rhp_url_buffer(a: *const Arena) -> *const u8;
        pub fn rhp_url_chunk_room(a: *const Arena, p: *const u8) -> usize;
        #[cfg(test)]
        pub fn rhp_url_error_types() -> c_int;
        pub fn rhp_url_parse(
            a: *mut Arena,
            base: *const Url,
            data: *const u8,
            length: usize,
        ) -> *mut Url;
        pub fn rhp_url_new(a: *mut Arena, special: bool) -> *mut Url;
        pub fn rhp_url_clone(a: *mut Arena, url: *const Url) -> *mut Url;
        pub fn rhp_url_free(url: *mut Url);
        pub fn rhp_url_set(
            a: *mut Arena,
            url: *mut Url,
            component: c_int,
            data: *const u8,
            length: usize,
        ) -> bool;
        pub fn rhp_url_set_port(
            a: *mut Arena,
            url: *mut Url,
            digits: *const u8,
            length: usize,
        ) -> bool;
        pub fn rhp_url_parse_basic(
            a: *mut Arena,
            url: *mut Url,
            base: *const Url,
            data: *const u8,
            length: usize,
            state: c_int,
        ) -> bool;
        pub fn rhp_url_set_null(url: *mut Url, component: c_int);
        pub fn rhp_url_text(url: *const Url, component: c_int) -> Text;
        pub fn rhp_url_port(url: *const Url) -> c_int;
        pub fn rhp_url_host_type(url: *const Url) -> c_int;
        pub fn rhp_url_is_special(url: *const Url) -> bool;
        pub fn rhp_url_is_file(url: *const Url) -> bool;
        pub fn rhp_url_has_opaque_path(url: *const Url) -> bool;
        pub fn rhp_url_serialize(
            a: *mut Arena,
            url: *const Url,
            unicode: bool,
            exclude_fragment: bool,
            write: Write,
            ctx: *mut c_void,
        );
        pub fn rhp_url_serialize_host(
            a: *mut Arena,
            url: *const Url,
            unicode: bool,
            write: Write,
            ctx: *mut c_void,
        );
        pub fn rhp_url_parse_ipv6(
            a: *mut Arena,
            data: *const u8,
            length: usize,
            error: *mut c_int,
        ) -> bool;
        pub fn rhp_url_percent_encode(
            a: *mut Arena,
            data: *const u8,
            length: usize,
            set: c_int,
            write: Write,
            ctx: *mut c_void,
        ) -> bool;
    }
}

/// `serialize_to_smart_str_callback`.
unsafe extern "C" fn write(data: *const u8, length: usize, ctx: *mut c_void) -> bool {
    // SAFETY: the calls below pass a `Vec<u8>` that nothing else uses
    // meanwhile; C passes `length` readable bytes.
    unsafe {
        let out = &mut *(ctx as *mut Vec<u8>);
        out.extend_from_slice(std::slice::from_raw_parts(data, length));
    }
    true
}

/// Text for the parser: a NUL follows it, as in a zend_string (lexbor may
/// look at it, and a context that is printed ends there).
pub struct Input(Vec<u8>);

impl Input {
    pub fn new(text: &[u8]) -> Input {
        Input([text, b"\0"].concat())
    }

    /// The text without the NUL.
    fn parts(&self) -> (*const u8, usize) {
        (self.0.as_ptr(), self.0.len() - 1)
    }
}

/// The components of a URL that are text, as `glue/lexbor_url.c` numbers
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Scheme = 0,
    Username = 1,
    Password = 2,
    Host = 3,
    Path = 5,
    Query = 6,
    Fragment = 7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostType {
    Domain,
    Opaque,
    Ipv4,
    Ipv6,
    Empty,
}

/// Where [`Url::parse_into`] starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    NoScheme = 0,
    PathStart = 1,
    File = 2,
    OpaquePath = 3,
}

/// The percent-encode sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeSet {
    Userinfo = 0,
    C0 = 1,
    Path = 2,
    /// The path set and the slash.
    PathSegment = 3,
    Query = 4,
    SpecialQuery = 5,
    /// With a plus for a space.
    Form = 6,
    Fragment = 7,
}

/// A validation error: lexbor's `lxb_url_error_type_t` and the text from
/// where it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: usize,
    pub context: Vec<u8>,
}

struct Raw(NonNull<sys::Arena>);

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: from rhp_url_arena_new, and the last reference: no Url of
        // it is left.
        unsafe { sys::rhp_url_arena_free(self.0.as_ptr()) };
    }
}

/// The parser, its log and the memory of its URLs (`lexbor_parser`,
/// `lexbor_mraw`, `lexbor_idna`).
#[derive(Clone)]
pub struct Arena(Rc<Raw>);

impl Arena {
    /// RINIT; `None` past memory_limit.
    pub fn new() -> Option<Arena> {
        super::setup();
        // SAFETY: no preconditions.
        let a = NonNull::new(unsafe { sys::rhp_url_arena_new() })?;
        Some(Arena(Rc::new(Raw(a))))
    }

    /// The C side changes the arena through this pointer only, and never
    /// calls back into Rust but for `write`, which does not use it.
    fn ptr(&self) -> *mut sys::Arena {
        self.0 .0.as_ptr()
    }

    fn own(&self, url: *mut sys::Url) -> Option<Url> {
        Some(Url {
            url: NonNull::new(url)?,
            arena: self.clone(),
        })
    }

    /// `lxb_url_parse`: `None` when it fails ([`Arena::take_errors`] says why).
    pub fn parse(&self, input: &Input, base: Option<&Url>) -> Option<Url> {
        let base = base.map_or(std::ptr::null(), |b| b.url.as_ptr() as *const _);
        let (data, length) = input.parts();
        // SAFETY: `base` is NULL or a live URL, only read.
        self.own(unsafe { sys::rhp_url_parse(self.ptr(), base, data, length) })
    }

    /// The URL without components that a builder fills. `special`: it will
    /// get a special scheme.
    pub fn empty_url(&self, special: bool) -> Option<Url> {
        // SAFETY: a live arena.
        self.own(unsafe { sys::rhp_url_new(self.ptr(), special) })
    }

    /// Takes the errors of the last call out of the log and hands them to
    /// `each`, one at a time: each context can be as long as the text.
    /// Ends early when `each` returns `false` or an error. `input` is the
    /// text of that call.
    pub fn take_errors<E>(
        &self,
        input: &Input,
        mut each: impl FnMut(Error) -> Result<bool, E>,
    ) -> Result<(), E> {
        let mut result = Ok(());
        let mut i = 0;
        // SAFETY: a live arena; `i` is below the log's length, which is read
        // again after each call.
        while i < unsafe { sys::rhp_url_log_length(self.ptr()) } {
            let mut at = std::ptr::null();
            // SAFETY: as above.
            let kind = unsafe { sys::rhp_url_log_entry(self.ptr(), i, &mut at) };
            let error = Error {
                kind: kind as usize,
                context: self.context(at, input),
            };
            match each(error) {
                Ok(true) => i += 1,
                Ok(false) => break,
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        // SAFETY: a live arena.
        unsafe { sys::rhp_url_log_clean(self.ptr()) };
        result
    }

    /// The C string at `at`, which points into `input`, the parser's copy of
    /// it, or a chunk of the arena (a host as it was decoded). It is empty
    /// where php reads memory it has freed.
    fn context(&self, at: *const u8, input: &Input) -> Vec<u8> {
        let room = |begin: *const u8, size: usize| {
            let offset = (at as usize).checked_sub(begin as usize)?;
            size.checked_sub(offset).filter(|&room| room > 0)
        };
        // SAFETY: a live arena; its buffer is NULL or a block of emalloc.
        let room = unsafe {
            let buffer = sys::rhp_url_buffer(self.ptr());
            room(input.0.as_ptr(), input.0.len())
                .or_else(|| room(buffer, crate::block_size(buffer as *mut c_void)))
                .unwrap_or_else(|| sys::rhp_url_chunk_room(self.ptr(), at))
        };
        if room == 0 {
            return Vec::new();
        }
        // SAFETY: `room` bytes from `at` are in one live block. Only those up
        // to the NUL are sure to be written, and only they are read.
        unsafe {
            let length = sys::strnlen(at as *const c_char, room);
            std::slice::from_raw_parts(at, length).to_vec()
        }
    }

    /// `lxb_url_parse_host_ipv6`: the kind of the error, if there is one,
    /// when `host` is no IPv6 address.
    pub fn check_ipv6(&self, host: &Input) -> Result<(), Option<usize>> {
        let (data, length) = host.parts();
        let mut error: c_int = -1;
        // SAFETY: a live arena.
        if unsafe { sys::rhp_url_parse_ipv6(self.ptr(), data, length, &mut error) } {
            Ok(())
        } else {
            Err(usize::try_from(error).ok())
        }
    }

    /// `php_uri_parser_whatwg_percent_encode_component`.
    pub fn percent_encode(&self, text: &[u8], set: EncodeSet) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        // SAFETY: a live arena; `out` as `write` needs it. The encoder reads
        // `text` only within its length.
        unsafe {
            sys::rhp_url_percent_encode(
                self.ptr(),
                text.as_ptr(),
                text.len(),
                set as c_int,
                write,
                &raw mut out as *mut c_void,
            )
        }
        .then_some(out)
    }
}

/// `lxb_url_t`.
pub struct Url {
    url: NonNull<sys::Url>,
    arena: Arena,
}

impl Drop for Url {
    fn drop(&mut self) {
        // SAFETY: a live URL, not used again; its arena still lives.
        unsafe { sys::rhp_url_free(self.url.as_ptr()) };
    }
}

impl Url {
    pub fn arena(&self) -> &Arena {
        &self.arena
    }

    /// `lxb_url_clone`; `None` past memory_limit.
    pub fn try_clone(&self) -> Option<Url> {
        // SAFETY: a live URL and arena.
        let url = unsafe { sys::rhp_url_clone(self.arena.ptr(), self.url.as_ptr()) };
        self.arena.own(url)
    }

    /// `lxb_url_api_*_set`: whether it succeeded. Empty text removes the
    /// component, where it can be missing.
    pub fn set(&mut self, component: Component, value: &Input) -> bool {
        let (data, length) = value.parts();
        // SAFETY: a live URL and arena.
        unsafe {
            sys::rhp_url_set(
                self.arena.ptr(),
                self.url.as_ptr(),
                component as c_int,
                data,
                length,
            )
        }
    }

    /// `lxb_url_api_port_set`.
    pub fn set_port(&mut self, port: Option<i64>) -> bool {
        let digits = port.map(|n| n.to_string()).unwrap_or_default();
        // SAFETY: a live URL and arena, which copies the digits.
        unsafe {
            sys::rhp_url_set_port(
                self.arena.ptr(),
                self.url.as_ptr(),
                digits.as_ptr(),
                digits.len(),
            )
        }
    }

    /// `lxb_url_parse_basic` into this URL, from `state`.
    pub fn parse_into(&mut self, base: Option<&Url>, input: &Input, state: State) -> bool {
        let base = base.map_or(std::ptr::null(), |b| b.url.as_ptr() as *const _);
        let (data, length) = input.parts();
        // SAFETY: a live URL and arena; `base` is NULL or another live URL.
        unsafe {
            sys::rhp_url_parse_basic(
                self.arena.ptr(),
                self.url.as_ptr(),
                base,
                data,
                length,
                state as c_int,
            )
        }
    }

    /// `lxb_url_{path,query,fragment}_set_null`; nothing for the others.
    pub fn set_null(&mut self, component: Component) {
        // SAFETY: a live URL.
        unsafe { sys::rhp_url_set_null(self.url.as_ptr(), component as c_int) }
    }

    /// The text of a component, `None` when it is null; the host's is
    /// [`Url::host`].
    pub fn text(&self, component: Component) -> Option<&[u8]> {
        // SAFETY: a live URL; the text is the URL's, which only `&mut self`
        // changes.
        unsafe {
            let t = sys::rhp_url_text(self.url.as_ptr(), component as c_int);
            (!t.data.is_null()).then(|| std::slice::from_raw_parts(t.data, t.length))
        }
    }

    pub fn port(&self) -> Option<u16> {
        // SAFETY: a live URL.
        u16::try_from(unsafe { sys::rhp_url_port(self.url.as_ptr()) }).ok()
    }

    /// `None` without a host.
    pub fn host_type(&self) -> Option<HostType> {
        // SAFETY: a live URL.
        match unsafe { sys::rhp_url_host_type(self.url.as_ptr()) } {
            1 => Some(HostType::Domain),
            2 => Some(HostType::Opaque),
            3 => Some(HostType::Ipv4),
            4 => Some(HostType::Ipv6),
            5 => Some(HostType::Empty),
            _ => None,
        }
    }

    pub fn is_special(&self) -> bool {
        // SAFETY: a live URL.
        unsafe { sys::rhp_url_is_special(self.url.as_ptr()) }
    }

    /// Whether the scheme is "file".
    pub fn is_file(&self) -> bool {
        // SAFETY: a live URL.
        unsafe { sys::rhp_url_is_file(self.url.as_ptr()) }
    }

    pub fn has_opaque_path(&self) -> bool {
        // SAFETY: a live URL.
        unsafe { sys::rhp_url_has_opaque_path(self.url.as_ptr()) }
    }

    /// `lxb_url_serialize`, with `unicode` `lxb_url_serialize_idna`.
    pub fn serialize(&self, unicode: bool, exclude_fragment: bool) -> Vec<u8> {
        let mut out = Vec::new();
        // SAFETY: a live URL and arena; `out` as `write` needs it.
        unsafe {
            sys::rhp_url_serialize(
                self.arena.ptr(),
                self.url.as_ptr(),
                unicode,
                exclude_fragment,
                write,
                &raw mut out as *mut c_void,
            )
        };
        out
    }

    /// `lxb_url_serialize_host`, with `unicode`
    /// `lxb_url_serialize_host_unicode`.
    pub fn host(&self, unicode: bool) -> Vec<u8> {
        let mut out = Vec::new();
        // SAFETY: as in `serialize`.
        unsafe {
            sys::rhp_url_serialize_host(
                self.arena.ptr(),
                self.url.as_ptr(),
                unicode,
                write,
                &raw mut out as *mut c_void,
            )
        };
        out
    }
}

#[cfg(test)]
mod tests;
