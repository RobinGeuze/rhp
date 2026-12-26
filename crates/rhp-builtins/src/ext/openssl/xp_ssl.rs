//! The TLS layer of socket streams (ssl://, tls://, tlsv1.x://, and
//! `stream_socket_enable_crypto` on tcp://): a port of ext/openssl/xp_ssl.c.
//! The session runs on the socket's own descriptor (`SSL_set_fd`), as php's
//! does, so errno-based errors read the same.
//!
//! Reads and writes run on a stream the VM lends out, without a host: their
//! errors go to the running builtin's ([`stream_errors::push`]) and are
//! reported with them. Setup and handshake may call PHP code
//! ([`callbacks`]), so they own the session while they run and borrow the
//! stream only between ([`Slot`]). Peer certificates to capture are
//! wrapped in `OpenSSLCertificate` objects afterwards.

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_void, CStr, CString};
use std::os::fd::RawFd;
use std::ptr;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rhp_values::{conv, ArrayKey, PhpArray, ResourceData, Thrown, Value};

use super::sys;
use crate::ext::libxml::ffi;
use crate::ext::uri::{self, UriParser};
use crate::main::streams::errno;
use crate::main::streams::plain_wrapper::{poll_fd, FdStream, SockInfo};
use crate::main::streams::stream_errors::{self, Code, Kind, StreamError, OF_STREAM};
use crate::zend::object_handlers::{object_to_number, CastTarget};
use crate::{Host, E_WARNING};

mod callbacks;

use callbacks::{raise, Callbacks, Deferred, EarlyState, OpGuard, Setup};

// STREAM_CRYPTO_METHOD_* bits
pub const IS_CLIENT: i64 = 1;
const SSLV3: i64 = 1 << 2;
const TLS1_0: i64 = 1 << 3;
const TLS1_1: i64 = 1 << 4;
const TLS1_2: i64 = 1 << 5;
const TLS1_3: i64 = 1 << 6;
/// `STREAM_CRYPTO_METHOD_TLS_ANY_CLIENT`.
pub const TLS_ANY_CLIENT: i64 = IS_CLIENT | TLS1_0 | TLS1_1 | TLS1_2 | TLS1_3;
pub const SSLV3_CLIENT: i64 = IS_CLIENT | SSLV3;
pub const TLS1_0_CLIENT: i64 = IS_CLIENT | TLS1_0;
pub const TLS1_1_CLIENT: i64 = IS_CLIENT | TLS1_1;
pub const TLS1_2_CLIENT: i64 = IS_CLIENT | TLS1_2;
pub const TLS1_3_CLIENT: i64 = IS_CLIENT | TLS1_3;
/// `STREAM_CRYPTO_METHOD_SSLv23_CLIENT` (the http wrapper's proxy tunnel).
pub const SSLV23_CLIENT: i64 = 57;

// STREAM_CRYPTO_STATUS_*
pub(super) const STATUS_NONE: i64 = 0;
pub(super) const STATUS_WANT_READ: i64 = 1;
pub(super) const STATUS_WANT_WRITE: i64 = 2;

const DEFAULT_VERIFY_DEPTH: u64 = 9;
const DEFAULT_RENEG_LIMIT: i64 = 2;
const DEFAULT_RENEG_WINDOW: i64 = 300;
const DEFAULT_STREAM_CIPHERS: &CStr = c"ECDHE-RSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-RSA-AES256-GCM-SHA384:ECDHE-ECDSA-AES256-GCM-SHA384:DHE-RSA-AES128-GCM-SHA256:DHE-DSS-AES128-GCM-SHA256:kEDH+AESGCM:ECDHE-RSA-AES128-SHA256:ECDHE-ECDSA-AES128-SHA256:ECDHE-RSA-AES128-SHA:ECDHE-ECDSA-AES128-SHA:ECDHE-RSA-AES256-SHA384:ECDHE-ECDSA-AES256-SHA384:ECDHE-RSA-AES256-SHA:ECDHE-ECDSA-AES256-SHA:DHE-RSA-AES128-SHA256:DHE-RSA-AES128-SHA:DHE-DSS-AES128-SHA256:DHE-RSA-AES256-SHA256:DHE-DSS-AES256-SHA:DHE-RSA-AES256-SHA:AES128-GCM-SHA256:AES256-GCM-SHA384:AES128:AES256:HIGH:!SSLv2:!aNULL:!eNULL:!EXPORT:!DES:!MD5:!RC4:!ADH";

/// Whether the OpenSSL headers rhp was built against leave `feature` on
/// (php's `#ifndef OPENSSL_NO_*` checks; build.rs exports the defines).
fn have(no: &str) -> bool {
    !env!("RHP_OPENSSL_NO").split(',').any(|n| n == no)
}

pub fn have_ssl3() -> bool {
    // OpenSSL 4 dropped SSLv3 without defining OPENSSL_NO_SSL3.
    super::version_number() < 0x4000_0000 && have("OPENSSL_NO_SSL3")
}
pub fn have_tls11() -> bool {
    have("OPENSSL_NO_TLS1_1_METHOD")
}
pub fn have_tls12() -> bool {
    have("OPENSSL_NO_TLS1_2_METHOD")
}
pub fn have_tls13() -> bool {
    have("OPENSSL_NO_TLS1_3")
}
fn have_tlsext() -> bool {
    have("OPENSSL_NO_TLSEXT")
}

fn min_proto() -> i64 {
    if have_ssl3() {
        SSLV3
    } else {
        TLS1_0
    }
}
fn max_proto() -> i64 {
    if have_tls13() {
        TLS1_3
    } else {
        TLS1_2
    }
}

/// `php_stream_warn(stream, code, ...)`.
fn warn(code: Code, msg: impl Into<Vec<u8>>) {
    stream_errors::push(StreamError::warning(code, OF_STREAM, msg));
}

/// `php_error(E_WARNING, ...)`: no function prefix, and no stream error.
fn warn_plain(msg: impl Into<Vec<u8>>) {
    stream_errors::push_kind(Kind::Plain, E_WARNING, msg.into());
}

fn cstr_bytes(p: *const c_char) -> Vec<u8> {
    if p.is_null() {
        return Vec::new();
    }
    unsafe { CStr::from_ptr(p) }.to_bytes().to_vec()
}

/// A C string of `b` up to its first NUL (what C code sees of a zend string).
fn cstring(b: &[u8]) -> CString {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    CString::new(&b[..end]).unwrap_or_default()
}

/// What `%s` prints of `b`.
fn shown(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

/// `before`, `arg`, `after`: a message quoting bytes.
fn quoting(before: &str, arg: &[u8], after: &str) -> Vec<u8> {
    [before.as_bytes(), arg, after.as_bytes()].concat()
}

// ---------------------------------------------------------------------------
// context options
// ---------------------------------------------------------------------------

/// The stream's `ssl` context options, read when an operation starts
/// (`GET_VER_OPT`). `has_ctx` is false for a stream without a context
/// (`fsockopen`).
#[derive(Clone, Default)]
pub struct Opts {
    pub has_ctx: bool,
    ssl: Option<PhpArray>,
    /// What [`Opts::with`] set.
    set: Vec<(String, Value)>,
}

impl Opts {
    /// From `stream_context_get_options()` of the stream's context.
    pub fn new(has_ctx: bool, options: &Value) -> Opts {
        let ssl = match options {
            Value::Array(a) => match a
                .get(&ArrayKey::from_bytes(b"ssl"))
                .map(rhp_values::ops::deref)
            {
                Some(Value::Array(s)) => Some(s),
                _ => None,
            },
            _ => None,
        };
        Opts {
            has_ctx,
            ssl,
            set: Vec::new(),
        }
    }

    /// These options as they are now: PHP code (a callback) has run since
    /// they were read. What [`Opts::with`] set stays, unless the context
    /// has got a value of its own.
    fn read_again(&self, host: &dyn Host, ctx: Option<&Value>) -> Opts {
        let mut now = stream_opts(host, ctx);
        for (name, v) in &self.set {
            if now.get(name).is_none() {
                now = now.with(name, v.clone());
            }
        }
        now
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        if !self.has_ctx {
            return None;
        }
        self.ssl
            .as_ref()?
            .get(&ArrayKey::from_bytes(name.as_bytes()))
            .map(rhp_values::ops::deref)
    }

    /// These options with `name` set (the http wrapper's proxy tunnel sets
    /// `peer_name` for the handshake).
    pub fn with(mut self, name: &str, v: Value) -> Opts {
        self.has_ctx = true;
        self.ssl
            .get_or_insert_with(PhpArray::new)
            .insert(ArrayKey::from_bytes(name.as_bytes()), v.clone());
        self.set.push((name.to_string(), v));
        self
    }

    fn is_true(&self, name: &str) -> Option<bool> {
        self.get(name).map(|v| conv::to_bool(&v))
    }

    /// `GET_VER_OPT_LONG`: `zval_get_long`, which warns about an object. An
    /// exception that makes is left with the host.
    fn long(&self, host: &mut dyn Host, name: &str) -> Option<i64> {
        let v = self.get(name)?;
        let n = match object_to_number(host, &v, CastTarget::Int) {
            Ok(n) => n,
            Err(t) => {
                raise(host, t);
                Some(Value::Int(1))
            }
        };
        Some(conv::to_int(&n.unwrap_or(v)))
    }

    /// `verify_depth`, for the certificate checks of a handshake.
    fn verify_depth(&self) -> u64 {
        self.get("verify_depth")
            .map_or(DEFAULT_VERIFY_DEPTH, |v| conv::to_int(&v) as u64)
    }

    /// `GET_VER_OPT_STRING`: `try_convert_to_string`.
    pub fn string(&self, name: &str) -> Option<Vec<u8>> {
        string_of(&self.get(name)?)
    }
}

/// `try_convert_to_string` of an option value (objects are left out).
fn string_of(v: &Value) -> Option<Vec<u8>> {
    match v {
        Value::Array(_) => {
            warn_plain("Array to string conversion");
            Some(b"Array".to_vec())
        }
        Value::Object(_) | Value::Resource(_) => None,
        v => Some(conv::to_string_bytes(v)),
    }
}

// ---------------------------------------------------------------------------
// the session
// ---------------------------------------------------------------------------

/// The renegotiation rate limit of a server session.
struct Reneg {
    prev_handshake: i64,
    limit: i64,
    window: i64,
    tokens: f32,
    should_close: bool,
    /// The context has a `reneg_limit_callback`: it decides (after the read
    /// that saw the limit exceeded) whether the connection closes.
    has_callback: bool,
    callback_due: bool,
}

/// An `SSL_CTX` this holds a reference to.
struct Ctx(*mut sys::SSL_CTX);

impl Clone for Ctx {
    fn clone(&self) -> Ctx {
        unsafe { sys::SSL_CTX_up_ref(self.0) };
        Ctx(self.0)
    }
}

impl Drop for Ctx {
    fn drop(&mut self) {
        unsafe { sys::SSL_CTX_free(self.0) };
    }
}

/// `php_openssl_sni_cert_t`.
#[derive(Clone)]
struct SniCert {
    name: CString,
    ctx: Ctx,
}

/// What OpenSSL's callbacks read. Behind its own allocation, each part in a
/// cell: they run while an operation has the session borrowed.
#[derive(Default)]
struct Shared {
    allow_self_signed: Cell<bool>,
    verify_depth: Cell<u64>,
    passphrase: RefCell<Option<Vec<u8>>>,
    sni: RefCell<Vec<SniCert>>,
    alpn: RefCell<Vec<u8>>,
    reneg: RefCell<Option<Reneg>>,
    callbacks: RefCell<Rc<Callbacks>>,
    /// The stream's resource (php's `stream->res`), not kept alive.
    stream: RefCell<Weak<ResourceData>>,
    /// The identity a client's TLS 1.3 PSK callback gave (OpenSSL reads it
    /// after the callback).
    psk_identity: RefCell<Option<Box<[u8; super::session::PSK_MAX_IDENTITY_LEN]>>>,
    /// Callbacks a read owes ([`FdStream::run_tls_callbacks`]).
    deferred: RefCell<Vec<Deferred>>,
}

impl Shared {
    /// What [`verify_callback`] reads of the options.
    fn set_verify_options(&self, opts: &Opts) {
        let allow = opts.is_true("allow_self_signed") == Some(true);
        self.allow_self_signed.set(allow);
        self.verify_depth.set(opts.verify_depth());
    }
}

/// php's `php_openssl_netstream_data_t` minus the socket half (that is the
/// stream's [`SockInfo`]).
pub struct SslSock {
    ssl: *mut sys::SSL,
    ctx: *mut sys::SSL_CTX,
    pub enable_on_connect: bool,
    pub is_client: bool,
    /// php's `ssl_active`.
    pub active: bool,
    pub method: i64,
    pub url_name: Option<Vec<u8>>,
    state_set: bool,
    /// php's `last_status`: what a non-blocking operation waits for
    /// (`stream_socket_get_crypto_status`).
    last_status: Cell<i64>,
    /// The http wrapper's response came from IIS or Google's frontend.
    pub talking_to_iis: bool,
    shared: Rc<Shared>,
    /// The client's early data still to send, and how much of it was sent.
    early_send: Option<Vec<u8>>,
    early_offset: usize,
    early_state: EarlyState,
    /// The stream's session is taken out by a setup or handshake, which put
    /// this in its place: php's would find `ssl_handle` set.
    busy: bool,
    /// The resource the callbacks of a stream not yet registered were given
    /// (see [`lend`]).
    registered: Option<Value>,
}

impl SslSock {
    pub fn new(enable_on_connect: bool, method: i64, url_name: Option<Vec<u8>>) -> SslSock {
        SslSock {
            ssl: ptr::null_mut(),
            ctx: ptr::null_mut(),
            enable_on_connect,
            is_client: false,
            active: false,
            method,
            url_name,
            state_set: false,
            last_status: Cell::new(STATUS_NONE),
            talking_to_iis: false,
            shared: Rc::default(),
            early_send: None,
            early_offset: 0,
            early_state: EarlyState::None,
            busy: false,
            registered: None,
        }
    }

    /// What stands in for `t` in its stream while an operation owns it.
    fn placeholder(t: &SslSock) -> SslSock {
        let mut p = SslSock::new(t.enable_on_connect, t.method, None);
        p.is_client = t.is_client;
        p.busy = true;
        p
    }

    /// `SSL_pending`.
    pub fn pending(&self) -> usize {
        if self.ssl.is_null() || !self.active {
            return 0;
        }
        unsafe { sys::SSL_pending(self.ssl) }.max(0) as usize
    }

    fn free_ctx(&mut self) {
        if !self.ctx.is_null() {
            // The context may outlive this stream.
            callbacks::clear_ctx_stream(self.ctx, &self.shared);
            unsafe { sys::SSL_CTX_free(self.ctx) };
            self.ctx = ptr::null_mut();
        }
    }
}

impl Drop for SslSock {
    fn drop(&mut self) {
        unsafe {
            if self.active {
                sys::SSL_shutdown(self.ssl);
                self.active = false;
            }
            if !self.ssl.is_null() {
                sys::SSL_free(self.ssl);
            }
        }
        self.free_ctx();
        // a panic in a callback of SSL_shutdown, once everything is freed
        if !std::thread::panicking() {
            super::with_callbacks(|| ());
        }
    }
}

/// php_openssl_get_ssl_stream_data_index.
fn data_index() -> c_int {
    static IDX: OnceLock<c_int> = OnceLock::new();
    *IDX.get_or_init(|| {
        super::init();
        unsafe {
            sys::SSL_get_ex_new_index(
                0,
                c"PHP stream index".as_ptr() as *mut c_void,
                None,
                None,
                None,
            )
        }
    })
}

/// The state of the stream `ssl` belongs to (it lives as long as `ssl`).
fn shared_of<'a>(ssl: *const sys::SSL) -> Option<&'a Shared> {
    let p = unsafe { sys::SSL_get_ex_data(ssl, data_index()) } as *const Shared;
    (!p.is_null()).then(|| unsafe { &*p })
}

// ---------------------------------------------------------------------------
// callbacks
// ---------------------------------------------------------------------------

/// `verify_callback`.
extern "C" fn verify_callback(preverify_ok: c_int, ctx: *mut sys::X509_STORE_CTX) -> c_int {
    super::guard(preverify_ok, || unsafe {
        let err = sys::X509_STORE_CTX_get_error(ctx);
        let depth = sys::X509_STORE_CTX_get_error_depth(ctx);
        let ssl = sys::X509_STORE_CTX_get_ex_data(ctx, sys::SSL_get_ex_data_X509_STORE_CTX_idx())
            as *const sys::SSL;
        let Some(sh) = shared_of(ssl) else {
            return preverify_ok;
        };
        callbacks::read_verify_options(sh);
        let mut ret = preverify_ok;
        if err == sys::X509_V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT && sh.allow_self_signed.get() {
            ret = 1;
        }
        if depth as u64 > sh.verify_depth.get() {
            ret = 0;
            sys::X509_STORE_CTX_set_error(ctx, sys::X509_V_ERR_CERT_CHAIN_TOO_LONG);
        }
        ret
    })
}

/// `php_openssl_passwd_callback`.
unsafe extern "C" fn passwd_callback(
    buf: *mut c_char,
    num: c_int,
    _verify: c_int,
    data: *mut c_void,
) -> c_int {
    super::guard(0, || {
        let sh = unsafe { &*(data as *const Shared) };
        match &*sh.passphrase.borrow() {
            Some(p) if p.len() < (num as usize).saturating_sub(1) => {
                unsafe {
                    ptr::copy_nonoverlapping(p.as_ptr(), buf.cast::<u8>(), p.len());
                    *buf.add(p.len()) = 0;
                }
                p.len() as c_int
            }
            _ => 0,
        }
    })
}

/// `php_openssl_info_callback`: rate-limit client-initiated renegotiation.
unsafe extern "C" fn info_callback(ssl: *const sys::SSL, where_: c_int, _ret: c_int) {
    super::guard((), || {
        if where_ & sys::SSL_CB_HANDSHAKE_START == 0 {
            return;
        }
        let Some(sh) = shared_of(ssl) else { return };
        let mut reneg = sh.reneg.borrow_mut();
        let Some(reneg) = reneg.as_mut() else { return };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        if reneg.prev_handshake == 0 {
            reneg.prev_handshake = now;
            return;
        }
        let elapsed = now - reneg.prev_handshake;
        reneg.prev_handshake = now;
        let rate = reneg.limit.checked_div(reneg.window).unwrap_or(0);
        reneg.tokens -= (elapsed * rate) as f32;
        if reneg.tokens < 0.0 {
            reneg.tokens = 0.0;
        }
        reneg.tokens += 1.0;
        if reneg.tokens > reneg.limit as f32 {
            reneg.should_close = true;
            if reneg.has_callback {
                reneg.callback_due = true;
            } else {
                warn(
                    Code::ProtocolError,
                    "SSL: client-initiated handshake rate limit exceeded by peer",
                );
            }
        }
    })
}

/// `php_openssl_server_sni_callback`.
unsafe extern "C" fn sni_callback(ssl: *mut sys::SSL, _al: *mut c_int, _arg: *mut c_void) -> c_int {
    super::guard(sys::SSL_TLSEXT_ERR_NOACK, || unsafe {
        let name = sys::SSL_get_servername(ssl, sys::TLSEXT_NAMETYPE_host_name);
        if name.is_null() {
            return sys::SSL_TLSEXT_ERR_NOACK;
        }
        let Some(sh) = shared_of(ssl) else {
            return sys::SSL_TLSEXT_ERR_NOACK;
        };
        let name = CStr::from_ptr(name).to_bytes();
        for cert in sh.sni.borrow().iter() {
            if matches_wildcard_name(name, cert.name.as_bytes()) {
                sys::SSL_set_SSL_CTX(ssl, cert.ctx.0);
                return sys::SSL_TLSEXT_ERR_OK;
            }
        }
        sys::SSL_TLSEXT_ERR_NOACK
    })
}

/// `php_openssl_server_alpn_callback`.
unsafe extern "C" fn alpn_callback(
    ssl: *mut sys::SSL,
    out: *mut *const c_uchar,
    outlen: *mut c_uchar,
    inp: *const c_uchar,
    inlen: c_uint,
    _arg: *mut c_void,
) -> c_int {
    super::guard(sys::SSL_TLSEXT_ERR_NOACK, || unsafe {
        let Some(sh) = shared_of(ssl) else {
            return sys::SSL_TLSEXT_ERR_NOACK;
        };
        let alpn = sh.alpn.borrow();
        let r = sys::SSL_select_next_proto(
            out as *mut *mut c_uchar,
            outlen,
            alpn.as_ptr(),
            alpn.len() as c_uint,
            inp,
            inlen,
        );
        if r != sys::OPENSSL_NPN_NEGOTIATED {
            return sys::SSL_TLSEXT_ERR_NOACK;
        }
        sys::SSL_TLSEXT_ERR_OK
    })
}

// ---------------------------------------------------------------------------
// errors
// ---------------------------------------------------------------------------

/// `php_openssl_handle_ssl_error`: whether to retry, and errno as php
/// leaves it (`err_no` is errno right after the SSL call).
fn handle_ssl_error(
    t: &SslSock,
    blocked: bool,
    eof: &mut bool,
    nr_bytes: c_int,
    is_init: bool,
    err_no: i32,
) -> (bool, i32) {
    let err = unsafe { sys::SSL_get_error(t.ssl, nr_bytes) };
    let mut errno_out = err_no;
    let retry;
    let syscall_clean = err == sys::SSL_ERROR_SYSCALL && unsafe { sys::ERR_peek_error() } == 0;
    match err {
        sys::SSL_ERROR_ZERO_RETURN => retry = false,
        sys::SSL_ERROR_WANT_READ | sys::SSL_ERROR_WANT_WRITE => {
            errno_out = libc::EAGAIN;
            retry = is_init || blocked;
            if !retry {
                t.last_status.set(if err == sys::SSL_ERROR_WANT_READ {
                    STATUS_WANT_READ
                } else {
                    STATUS_WANT_WRITE
                });
            }
        }
        _ if syscall_clean => {
            if nr_bytes == 0 {
                if !t.talking_to_iis && unsafe { sys::ERR_get_error() } != 0 {
                    warn(Code::ProtocolError, "SSL: fatal protocol error");
                }
                unsafe {
                    sys::SSL_set_shutdown(
                        t.ssl,
                        sys::SSL_SENT_SHUTDOWN | sys::SSL_RECEIVED_SHUTDOWN,
                    )
                };
                *eof = true;
            } else {
                warn(
                    Code::ProtocolError,
                    format!("SSL: {}", crate::main::streams::strerror(err_no)),
                );
            }
            retry = false;
        }
        _ => {
            let mut ecode = unsafe { sys::ERR_get_error() };
            if sys::ERR_GET_REASON(ecode) == sys::SSL_R_NO_SHARED_CIPHER {
                warn(
                    Code::ProtocolError,
                    "SSL_R_NO_SHARED_CIPHER: no suitable shared cipher could be used.  \
                     This could be because the server is missing an SSL certificate \
                     (local_cert context option)",
                );
            } else {
                let mut msgs: Vec<String> = Vec::new();
                loop {
                    let mut buf = [0 as c_char; 512];
                    unsafe { sys::ERR_error_string_n(ecode, buf.as_mut_ptr(), buf.len()) };
                    msgs.push(String::from_utf8_lossy(&cstr_bytes(buf.as_ptr())).into_owned());
                    ecode = unsafe { sys::ERR_get_error() };
                    if ecode == 0 {
                        break;
                    }
                }
                warn(
                    Code::ProtocolError,
                    format!(
                        "SSL operation failed with code {err}. OpenSSL Error messages:\n{}",
                        msgs.join("\n"),
                    ),
                );
            }
            retry = false;
            errno_out = 0;
        }
    }
    (retry, errno_out)
}

// ---------------------------------------------------------------------------
// peer verification
// ---------------------------------------------------------------------------

/// `php_openssl_matches_wildcard_name`.
fn matches_wildcard_name(subject: &[u8], cert: &[u8]) -> bool {
    if subject.eq_ignore_ascii_case(cert) {
        return true;
    }
    let Some(w) = cert.iter().position(|&c| c == b'*') else {
        return false;
    };
    if cert[..w].contains(&b'.') {
        return false;
    }
    let prefix = w;
    if prefix > 0
        && (subject.len() < prefix || !subject[..prefix].eq_ignore_ascii_case(&cert[..prefix]))
    {
        return false;
    }
    let suffix = &cert[w + 1..];
    if suffix.len() + prefix <= subject.len() {
        let tail = &subject[subject.len() - suffix.len()..];
        return tail.eq_ignore_ascii_case(suffix)
            && !subject[prefix..subject.len() - suffix.len()].contains(&b'.');
    }
    false
}

/// `EXPAND_IPV6_ADDRESS`.
fn expand_ipv6(b: &[u8]) -> String {
    (0..8)
        .map(|i| format!("{:X}", (b[2 * i] as u16) << 8 | b[2 * i + 1] as u16))
        .collect::<Vec<_>>()
        .join(":")
}

unsafe extern "C" fn free_general_name(p: *mut c_void) {
    unsafe { sys::GENERAL_NAME_free(p as *mut sys::GENERAL_NAME) };
}

/// `php_openssl_matches_san_list`: `(matched, has_service_id)`.
fn matches_san_list(peer: *mut sys::X509, subject: &[u8]) -> (bool, bool) {
    let names = unsafe {
        sys::X509_get_ext_d2i(
            peer,
            sys::NID_subject_alt_name,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    } as *mut sys::OPENSSL_STACK;
    let count = if names.is_null() {
        -1
    } else {
        unsafe { sys::OPENSSL_sk_num(names) }
    };
    let free = || {
        if !names.is_null() {
            unsafe { sys::OPENSSL_sk_pop_free(names, free_general_name) };
        }
    };
    let mut has_service_id = false;
    let subject_ipv6 = crate::main::network::pton6(subject).map(|a| expand_ipv6(&a));
    for i in 0..count {
        let san = unsafe { &*(sys::OPENSSL_sk_value(names, i) as *const sys::GENERAL_NAME) };
        match san.type_ {
            sys::GEN_DNS => {
                has_service_id = true;
                let s = san.d as *const sys::ASN1_STRING;
                let mut out: *mut c_uchar = ptr::null_mut();
                if unsafe { sys::ASN1_STRING_to_UTF8(&mut out, s) } < 0 {
                    continue;
                }
                let mut name = cstr_bytes(out as *const c_char);
                let len = unsafe { sys::ASN1_STRING_length(s) } as usize;
                unsafe { super::openssl_free(out) };
                if len != name.len() {
                    // null-byte poisoning
                    continue;
                }
                if name.last() == Some(&b'.') {
                    name.pop();
                }
                if matches_wildcard_name(subject, &name) {
                    free();
                    return (true, has_service_id);
                }
            }
            sys::GEN_IPADD => {
                let s = san.d as *const sys::ASN1_STRING;
                let len = unsafe { sys::ASN1_STRING_length(s) };
                let data = unsafe { sys::ASN1_STRING_get0_data(s) };
                if len == 4 {
                    let b = unsafe { std::slice::from_raw_parts(data, 4) };
                    let ip = format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
                    if subject.eq_ignore_ascii_case(ip.as_bytes()) {
                        free();
                        return (true, has_service_id);
                    }
                } else if len == 16 {
                    if let Some(sub) = &subject_ipv6 {
                        let b = unsafe { std::slice::from_raw_parts(data, 16) };
                        if sub.eq_ignore_ascii_case(&expand_ipv6(b)) {
                            free();
                            return (true, has_service_id);
                        }
                    }
                }
            }
            sys::GEN_URI => has_service_id = true,
            sys::GEN_OTHERNAME => {
                // SRV-ID, matched by OID
                let other = unsafe { &*(san.d as *const sys::OTHERNAME) };
                let mut oid = [0 as c_char; 32];
                let n = unsafe { sys::OBJ_obj2txt(oid.as_mut_ptr(), 32, other.type_id, 1) };
                if n > 0 && cstr_bytes(oid.as_ptr()) == b"1.3.6.1.5.5.7.8.7" {
                    has_service_id = true;
                }
            }
            _ => {}
        }
    }
    free();
    (false, has_service_id)
}

/// `php_openssl_matches_common_name`.
fn matches_common_name(peer: *mut sys::X509, subject: &[u8]) -> bool {
    // The first CN, however long it is.
    let cn = unsafe {
        let name = sys::X509_get_subject_name(peer);
        let i = sys::X509_NAME_get_index_by_NID(name, sys::NID_commonName, -1);
        let entry = if i == -1 {
            ptr::null_mut()
        } else {
            sys::X509_NAME_get_entry(name, i)
        };
        if entry.is_null() {
            warn(
                Code::NetworkRecvFailed,
                "Unable to locate peer certificate CN",
            );
            return false;
        }
        super::backend::asn1_string_bytes(sys::X509_NAME_ENTRY_get_data(entry))
    };
    if cn.contains(&0) {
        warn(
            Code::AuthFailed,
            quoting("Peer certificate CN=`", shown(&cn), "' is malformed"),
        );
        false
    } else if matches_wildcard_name(subject, &cn) {
        true
    } else {
        let mut m = quoting(
            "Peer certificate CN=`",
            shown(&cn),
            "' did not match expected CN=`",
        );
        m.extend_from_slice(shown(subject));
        m.push(b'\'');
        warn(Code::AuthFailed, m);
        false
    }
}

/// `php_openssl_x509_fingerprint_is_equal`.
fn fingerprint_is_equal(peer: *mut sys::X509, method: &[u8], expected: &[u8]) -> bool {
    let md = super::backend::md_by_name(&cstring(method));
    if md.is_null() {
        warn(Code::Generic, "Unknown digest algorithm");
        return false;
    }
    let mut buf = [0u8; sys::EVP_MAX_MD_SIZE as usize];
    let mut n: c_uint = 0;
    let ok = unsafe { sys::X509_digest(peer, md, buf.as_mut_ptr(), &mut n) };
    super::backend::release_md(md);
    if ok == 0 {
        super::store_errors();
        warn(Code::EncodingFailed, "Could not generate signature");
        return false;
    }
    expected.eq_ignore_ascii_case(super::backend::hex(&buf[..n as usize]).as_bytes())
}

/// `php_openssl_x509_fingerprint_match`.
fn fingerprint_match(peer: *mut sys::X509, val: &Value) -> bool {
    const FORM: &str = "Invalid peer_fingerprint array; [algo => fingerprint] form required";
    const NO_MATCH: &str = "peer_fingerprint match failure";
    match val {
        Value::Str(s) => {
            let method: &[u8] = match s.len() {
                32 => b"md5",
                40 => b"sha1",
                _ => {
                    warn(
                        Code::AuthFailed,
                        "peer_fingerprint length doesn't match a md5 or sha1 hash",
                    );
                    return false;
                }
            };
            if !fingerprint_is_equal(peer, method, s.as_bytes()) {
                warn(Code::AuthFailed, NO_MATCH);
                return false;
            }
            true
        }
        Value::Array(a) => {
            if a.is_empty() {
                warn(Code::Generic, FORM);
                return false;
            }
            for (k, v) in a.iter() {
                // (php does not look through a reference here)
                let (ArrayKey::Str(k), Value::Str(fp)) = (k, v) else {
                    warn(Code::Generic, FORM);
                    return false;
                };
                if !fingerprint_is_equal(peer, k.as_bytes(), fp.as_bytes()) {
                    warn(Code::AuthFailed, NO_MATCH);
                    return false;
                }
            }
            true
        }
        _ => {
            warn(
                Code::Generic,
                "Invalid peer_fingerprint value; fingerprint string or array of the form [algo => fingerprint] required",
            );
            false
        }
    }
}

/// `php_openssl_apply_peer_verification_policy`.
fn apply_peer_verification_policy(t: &SslSock, peer: *mut sys::X509, opts: &Opts) -> bool {
    let must_verify_peer = opts.is_true("verify_peer").unwrap_or(t.is_client);
    let must_verify_peer_name = opts.is_true("verify_peer_name").unwrap_or(t.is_client);
    let fingerprint = opts.get("peer_fingerprint");
    if (must_verify_peer || must_verify_peer_name || fingerprint.is_some()) && peer.is_null() {
        warn(Code::NetworkRecvFailed, "Could not get peer certificate");
        return false;
    }
    if must_verify_peer {
        let err = unsafe { sys::SSL_get_verify_result(t.ssl) } as c_int;
        let ok = err == sys::X509_V_OK
            || (err == sys::X509_V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT
                && opts.is_true("allow_self_signed") == Some(true));
        if !ok {
            let text = cstr_bytes(unsafe { sys::X509_verify_cert_error_string(err as c_long) });
            let before = format!("Could not verify peer: code:{err} ");
            warn(Code::AuthFailed, quoting(&before, &text, ""));
            return false;
        }
    }
    if let Some(fp) = fingerprint {
        if matches!(fp, Value::Str(_) | Value::Array(_)) {
            if !fingerprint_match(peer, &fp) {
                return false;
            }
        } else {
            warn(
                Code::AuthFailed,
                "Expected peer fingerprint must be a string or an array",
            );
            return false;
        }
    }
    if must_verify_peer_name {
        let mut peer_name = opts.string("peer_name");
        if peer_name.is_none() && t.is_client {
            peer_name = t.url_name.clone();
        }
        let Some(name) = peer_name else {
            return false;
        };
        let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())];
        let (matched, has_service_id) = matches_san_list(peer, name);
        if matched {
            return true;
        } else if has_service_id {
            warn(
                Code::AuthFailed,
                quoting(
                    "Peer certificate subjectAltName did not match expected name `",
                    name,
                    "'",
                ),
            );
            return false;
        }
        return matches_common_name(peer, name);
    }
    true
}

// ---------------------------------------------------------------------------
// setup
// ---------------------------------------------------------------------------

/// `php_openssl_check_path_ex` for a context option: the absolute path, or
/// `None` after a warning.
fn check_path(path: &[u8], option: &str) -> Option<CString> {
    if path.is_empty() {
        return Some(CString::default());
    }
    let msg = if path.contains(&0) {
        "must not contain any null bytes"
    } else {
        let real = crate::zend::virtual_cwd::expand_filepath(path);
        if path.len() < libc::PATH_MAX as usize && real.len() < libc::PATH_MAX as usize {
            if !crate::main::fopen_wrappers::check_queued(&real, true) {
                return None;
            }
            return Some(CString::new(real).unwrap_or_default());
        }
        "must be a valid file path"
    };
    warn(Code::InvalidPath, format!("Path for {option} option {msg}"));
    None
}

fn ini_string(name: &[u8]) -> Option<Vec<u8>> {
    crate::main::ini::ini_value(name)
        .flatten()
        .filter(|v| !v.is_empty())
}

/// `php_openssl_load_stream_cafile`: the certificates added.
fn load_stream_cafile(store: *mut sys::X509_STORE, cafile: &[u8]) -> i64 {
    let (scheme, _) = crate::main::streams::split_scheme(cafile);
    let data = if scheme == b"file" {
        std::fs::read(crate::zend::virtual_cwd::os_path(
            crate::main::streams::file_path(cafile),
        ))
        .ok()
    } else {
        None
    };
    let remote = matches!(
        &scheme.to_ascii_lowercase()[..],
        b"http" | b"https" | b"ftp" | b"ftps" | b"data"
    );
    let Some(data) = data.filter(|_| !remote) else {
        if remote {
            // (an error of the stream the file would come from)
            let label = match &scheme.to_ascii_lowercase()[..] {
                b"data" => "RFC2397",
                b"ftp" | b"ftps" => "ftp",
                _ => "http",
            };
            let msg = "remote cafile streams are disabled for security purposes";
            stream_errors::push(StreamError::warning(Code::PermissionDenied, label, msg));
        } else {
            warn_plain(quoting(
                "failed loading cafile stream: `",
                shown(cafile),
                "'",
            ));
        }
        return 0;
    };
    let mut added = 0;
    let mut buffer: Option<Vec<u8>> = None;
    for line in data.split_inclusive(|&b| b == b'\n') {
        match &mut buffer {
            None => {
                if line == b"-----BEGIN CERTIFICATE-----\n"
                    || line == b"-----BEGIN CERTIFICATE-----\r\n"
                {
                    buffer = Some(line.to_vec());
                }
            }
            Some(buf) => {
                buf.extend_from_slice(line);
                if line == b"-----END CERTIFICATE-----"
                    || line == b"-----END CERTIFICATE-----\n"
                    || line == b"-----END CERTIFICATE-----\r\n"
                {
                    let pem = buffer.take().unwrap_or_default();
                    let bio = super::mem_buf(&pem);
                    let cert = super::backend::pem_read_bio_x509(bio.p);
                    if !cert.is_null() {
                        if unsafe { sys::X509_STORE_add_cert(store, cert) } != 0 {
                            added += 1;
                        }
                        unsafe { sys::X509_free(cert) };
                    }
                }
            }
        }
    }
    if added == 0 {
        let msg = quoting("no valid certs found cafile stream: '", shown(cafile), "'");
        stream_errors::push(StreamError::warning(Code::DecodingFailed, "plainfile", msg));
    }
    added
}

/// `php_openssl_enable_peer_verification`.
fn enable_peer_verification(ctx: *mut sys::SSL_CTX, is_client: bool, opts: &Opts) -> bool {
    let mut cafile = opts.string("cafile");
    let mut capath = opts.string("capath");
    match &cafile {
        None => cafile = ini_string(b"openssl.cafile"),
        Some(f) if !is_client => {
            let c = cstring(f);
            let names = unsafe { sys::SSL_load_client_CA_file(c.as_ptr()) };
            if names.is_null() {
                warn(
                    Code::InvalidFormat,
                    "SSL: failed loading CA names from cafile",
                );
                return false;
            }
            unsafe { sys::SSL_CTX_set_client_CA_list(ctx, names) };
        }
        Some(_) => {}
    }
    if capath.is_none() {
        capath = ini_string(b"openssl.capath");
    }
    if cafile.is_some() || capath.is_some() {
        let f = cafile.as_deref().map(cstring);
        let p = capath.as_deref().map(cstring);
        let ok = unsafe {
            sys::SSL_CTX_load_verify_locations(
                ctx,
                f.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
                p.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
            )
        };
        if ok == 0 {
            unsafe { sys::ERR_clear_error() };
            if let Some(f) = &cafile {
                if load_stream_cafile(unsafe { sys::SSL_CTX_get_cert_store(ctx) }, f) == 0 {
                    return false;
                }
            }
        }
    } else if is_client && unsafe { sys::SSL_CTX_set_default_verify_paths(ctx) } == 0 {
        warn(
            Code::ProtocolError,
            "Unable to set default verify locations and no CA settings specified",
        );
        return false;
    }
    unsafe { sys::SSL_CTX_set_verify(ctx, sys::SSL_VERIFY_PEER, Some(verify_callback)) };
    true
}

fn disable_peer_verification(ctx: *mut sys::SSL_CTX) {
    unsafe { sys::SSL_CTX_set_verify(ctx, sys::SSL_VERIFY_NONE, None) };
}

/// `php_openssl_set_local_cert`.
fn set_local_cert(ctx: *mut sys::SSL_CTX, opts: &Opts) -> bool {
    let Some(certfile) = opts.string("local_cert") else {
        return true;
    };
    let Some(mut resolved) = check_path(&certfile, "local_cert in ssl stream context") else {
        warn(
            Code::NotFound,
            quoting(
                "Unable to get real path of certificate file `",
                shown(&certfile),
                "'",
            ),
        );
        return false;
    };
    if super::with_callbacks(|| unsafe {
        sys::SSL_CTX_use_certificate_chain_file(ctx, resolved.as_ptr())
    }) != 1
    {
        warn(
            Code::WriteFailed,
            quoting("Unable to set local cert chain file `", shown(&certfile), "'; Check that your cafile/capath settings include details of your certificate and its issuer"),
        );
        return false;
    }
    if let Some(pk) = opts.string("local_pk") {
        match check_path(&pk, "local_pk in ssl stream context") {
            Some(p) => resolved = p,
            None => {
                warn(
                    Code::NotFound,
                    quoting(
                        "Unable to get real path of private key file `",
                        shown(&pk),
                        "'",
                    ),
                );
                return false;
            }
        }
    }
    if super::with_callbacks(|| unsafe {
        sys::SSL_CTX_use_PrivateKey_file(ctx, resolved.as_ptr(), sys::SSL_FILETYPE_PEM)
    }) != 1
    {
        warn(
            Code::WriteFailed,
            quoting("Unable to set private key file `", resolved.as_bytes(), "'"),
        );
        return false;
    }
    if unsafe { sys::SSL_CTX_check_private_key(ctx) } == 0 {
        warn(
            Code::PermissionDenied,
            "Private key does not match certificate!",
        );
    }
    true
}

fn min_proto_flag(flags: i64) -> i64 {
    let mut ver = min_proto();
    while ver <= max_proto() {
        if flags & ver != 0 {
            return ver;
        }
        ver <<= 1;
    }
    max_proto()
}

fn max_proto_flag(flags: i64) -> i64 {
    let mut ver = max_proto();
    while ver >= min_proto() {
        if flags & ver != 0 {
            return ver;
        }
        ver >>= 1;
    }
    TLS1_3
}

fn map_proto_version(flag: i64) -> c_int {
    match flag {
        TLS1_3 if have_tls13() => sys::TLS1_3_VERSION,
        TLS1_2 => sys::TLS1_2_VERSION,
        TLS1_1 => sys::TLS1_1_VERSION,
        TLS1_0 => sys::TLS1_VERSION,
        SSLV3 if have_ssl3() => sys::SSL3_VERSION,
        _ => sys::TLS1_2_VERSION,
    }
}

/// `php_openssl_get_proto_version_flags`.
fn proto_version_flags(mut flags: i64, min: i64, max: i64) -> i64 {
    let min = if min == 0 { min_proto_flag(flags) } else { min };
    let max = if max == 0 { max_proto_flag(flags) } else { max };
    let mut ver = min_proto();
    while ver <= max_proto() {
        if ver >= min && ver <= max {
            flags |= ver;
        } else {
            flags &= !ver;
        }
        ver <<= 1;
    }
    flags
}

/// `php_openssl_set_server_specific_opts`.
fn set_server_specific_opts(ctx: *mut sys::SSL_CTX, opts: &Opts) -> bool {
    if opts.get("rsa_key_size").is_some() {
        warn(
            Code::Generic,
            "rsa_key_size context option has been removed",
        );
    }
    if let Some(dh) = opts.get("dh_param") {
        let Some(path) = string_of(&dh) else {
            return false;
        };
        let c = cstring(&path);
        let bio = unsafe { sys::BIO_new_file(c.as_ptr(), c"r".as_ptr()) };
        if bio.is_null() {
            warn(Code::NotFound, "Invalid dh_param");
            return false;
        }
        let pkey = unsafe { sys::PEM_read_bio_Parameters(bio, ptr::null_mut()) };
        unsafe { sys::BIO_free(bio) };
        if pkey.is_null() {
            warn(Code::ReadFailed, "Failed reading DH params");
            return false;
        }
        if unsafe { sys::SSL_CTX_set0_tmp_dh_pkey(ctx, pkey) } == 0 {
            warn(Code::WriteFailed, "Failed assigning DH params");
            unsafe { sys::EVP_PKEY_free(pkey) };
            return false;
        }
    }
    let mut options = unsafe { sys::SSL_CTX_get_options(ctx) };
    if opts.is_true("single_dh_use") != Some(false) {
        options |= sys::SSL_OP_SINGLE_DH_USE;
    }
    if opts.is_true("honor_cipher_order") != Some(false) {
        options |= sys::SSL_OP_CIPHER_SERVER_PREFERENCE;
    }
    unsafe { sys::SSL_CTX_set_options(ctx, options) };
    true
}

/// `php_openssl_create_sni_server_ctx`.
fn create_sni_server_ctx(cert: &CStr, key: &CStr) -> *mut sys::SSL_CTX {
    let ctx = unsafe { sys::SSL_CTX_new(sys::TLS_server_method()) };
    if ctx.is_null() {
        warn(Code::CreateFailed, "Failed to create the SSL context");
        return ptr::null_mut();
    }
    if super::with_callbacks(|| unsafe {
        sys::SSL_CTX_use_certificate_chain_file(ctx, cert.as_ptr())
    }) != 1
    {
        warn(
            Code::ReadFailed,
            quoting("Failed setting local cert chain file `", cert.to_bytes(), "'; check that your cafile/capath settings include details of your certificate and its issuer"),
        );
        unsafe { sys::SSL_CTX_free(ctx) };
        return ptr::null_mut();
    }
    if super::with_callbacks(|| unsafe {
        sys::SSL_CTX_use_PrivateKey_file(ctx, key.as_ptr(), sys::SSL_FILETYPE_PEM)
    }) != 1
    {
        warn(
            Code::ReadFailed,
            quoting(
                "Failed setting private key from file `",
                key.to_bytes(),
                "'",
            ),
        );
        unsafe { sys::SSL_CTX_free(ctx) };
        return ptr::null_mut();
    }
    ctx
}

/// `php_openssl_enable_server_sni`.
fn enable_server_sni(t: &mut SslSock, opts: &Opts, verify_peer: bool) -> bool {
    if opts.is_true("SNI_enabled") == Some(false) {
        return true;
    }
    let Some(certs) = opts.get("SNI_server_certs") else {
        return true;
    };
    let Value::Array(certs) = certs else {
        warn(
            Code::Generic,
            "SNI_server_certs requires an array mapping host names to cert paths",
        );
        return false;
    };
    if certs.is_empty() {
        warn(
            Code::Generic,
            "SNI_server_certs host cert array must not be empty",
        );
        return false;
    }
    for (key, current) in certs.iter() {
        let ArrayKey::Str(key) = key else {
            warn(
                Code::Generic,
                "SNI_server_certs array requires string host name keys",
            );
            return false;
        };
        let ctx = match rhp_values::ops::deref(current) {
            Value::Array(a) => {
                let get = |n: &[u8]| a.get(&ArrayKey::from_bytes(n)).map(rhp_values::ops::deref);
                let Some(cert) = get(b"local_cert") else {
                    warn(Code::Generic, "local_cert not present in the array");
                    return false;
                };
                let Some(cert) = string_of(&cert) else {
                    return false;
                };
                let Some(cert_path) =
                    check_path(&cert, "SNI_server_certs local_cert in ssl stream context")
                else {
                    warn(
                        Code::OpenFailed,
                        quoting(
                            "Failed setting local cert chain file `",
                            &cert,
                            "'; could not open file",
                        ),
                    );
                    return false;
                };
                let Some(pk) = get(b"local_pk") else {
                    warn(Code::Generic, "local_pk not present in the array");
                    return false;
                };
                let Some(pk) = string_of(&pk) else {
                    return false;
                };
                let Some(pk_path) =
                    check_path(&pk, "SNI_server_certs local_pk in ssl stream context")
                else {
                    warn(
                        Code::OpenFailed,
                        quoting(
                            "Failed setting local private key file `",
                            &pk,
                            "';  could not open file",
                        ),
                    );
                    return false;
                };
                create_sni_server_ctx(&cert_path, &pk_path)
            }
            Value::Str(s) => {
                match check_path(s.as_bytes(), "SNI_server_certs in ssl stream context") {
                    Some(p) => create_sni_server_ctx(&p, &p),
                    None => {
                        warn(
                            Code::NotFound,
                            quoting(
                                "Failed setting local cert chain file `",
                                s.as_bytes(),
                                "'; file not found",
                            ),
                        );
                        ptr::null_mut()
                    }
                }
            }
            _ => {
                warn(
                    Code::Generic,
                    "SNI_server_certs options values must be of type array|string",
                );
                ptr::null_mut()
            }
        };
        if ctx.is_null() {
            return false;
        }
        t.shared.sni.borrow_mut().push(SniCert {
            name: cstring(key.as_bytes()),
            ctx: Ctx(ctx),
        });
        if !verify_peer {
            disable_peer_verification(ctx);
        } else if !enable_peer_verification(ctx, t.is_client, opts) {
            return false;
        }
    }
    unsafe { sys::SSL_CTX_set_servername_cb(t.ctx, sni_callback) };
    true
}

/// `php_openssl_alpn_protos_parse`.
fn alpn_protos_parse(input: &[u8]) -> Option<Vec<u8>> {
    let input = &input[..input.iter().position(|&c| c == 0).unwrap_or(input.len())];
    if input.len() >= 65535 {
        return None;
    }
    let mut out = vec![0u8; input.len() + 1];
    let mut start = 0;
    for i in 0..=input.len() {
        if i == input.len() || input[i] == b',' {
            if i - start > 255 {
                return None;
            }
            out[start] = (i - start) as u8;
            start = i + 1;
        } else {
            out[i + 1] = input[i];
        }
    }
    Some(out)
}

/// The stream a setup or handshake works on. It is looked up anew each time:
/// the PHP code a callback runs has the stream table in between.
enum Slot<'a> {
    /// Not (or no longer) a resource: a connecting client, an http stream.
    Own(&'a mut FdStream),
    Res(&'a Value),
}

impl Slot<'_> {
    fn with<R>(&mut self, host: &mut dyn Host, f: impl FnOnce(&mut FdStream) -> R) -> Option<R> {
        match self {
            Slot::Own(s) => Some(f(s)),
            Slot::Res(v) => host.stream_fd_mut(v).map(f),
        }
    }
}

/// What a new session shares with that of a session stream.
struct Parent {
    ctx: *mut sys::SSL_CTX,
    ssl: *mut sys::SSL,
    alpn: Vec<u8>,
    sni: Vec<SniCert>,
    callbacks: Rc<Callbacks>,
}

/// A session stream: `stream_socket_enable_crypto`'s fourth argument, the
/// `session_stream` option, the server of an accepted client.
enum Session {
    /// Not a stream with the TLS ops.
    NotSsl,
    Ssl(Parent),
}

/// The session of the session stream `v`.
fn session_stream(host: &mut dyn Host, v: &Value) -> Session {
    let Some(f) = host.stream_fd_mut(v).filter(|f| has_tls_ops(f)) else {
        return Session::NotSsl;
    };
    let Some(t) = &f.tls else {
        return Session::Ssl(Parent {
            ctx: ptr::null_mut(),
            ssl: ptr::null_mut(),
            alpn: Vec::new(),
            sni: Vec::new(),
            callbacks: Rc::default(),
        });
    };
    set_stream(&t.shared, v);
    Session::Ssl(Parent {
        ctx: t.ctx,
        ssl: t.ssl,
        alpn: t.shared.alpn.borrow().clone(),
        sni: t.shared.sni.borrow().clone(),
        callbacks: t.shared.callbacks.borrow().clone(),
    })
}

/// Remember the resource callbacks get.
fn set_stream(sh: &Shared, res: &Value) {
    if let Value::Resource(r) = res {
        *sh.stream.borrow_mut() = Rc::downgrade(r);
    }
}

/// `php_openssl_create_server_ctx` (which creates a client's too): `false`
/// is FAILURE, an exception with the host.
fn create_ctx(cx: &mut Setup, method_flags: i64) -> bool {
    let opts = cx.opts;
    let t = &mut *cx.t;
    super::init();
    let m = unsafe {
        if t.is_client {
            sys::TLS_client_method()
        } else {
            sys::TLS_server_method()
        }
    };
    // left by a setup that failed after creating it
    t.free_ctx();
    t.ctx = unsafe { sys::SSL_CTX_new(m) };
    if t.ctx.is_null() {
        warn(Code::CreateFailed, "SSL context creation failure");
        return false;
    }
    callbacks::set_ctx_stream(t.ctx, &t.shared);
    let min_version = opts.long(cx.host, "min_proto_version").unwrap_or(0);
    let max_version = opts.long(cx.host, "max_proto_version").unwrap_or(0);
    let method_flags = proto_version_flags(method_flags, min_version, max_version);
    let mut options = sys::SSL_OP_ALL;
    if opts.is_true("no_ticket") == Some(true) {
        options |= sys::SSL_OP_NO_TICKET;
    }
    if let Some(n) = opts.long(cx.host, "num_tickets").filter(|&n| n >= 0) {
        unsafe { sys::SSL_CTX_set_num_tickets(t.ctx, n as usize) };
    }
    options &= !sys::SSL_OP_DONT_INSERT_EMPTY_FRAGMENTS;
    options |= sys::SSL_OP_IGNORE_UNEXPECTED_EOF;
    if opts.is_true("disable_compression") != Some(false) {
        options |= sys::SSL_OP_NO_COMPRESSION;
    }
    let mut verify_peer = false;
    if opts.is_true("verify_peer") == Some(false) {
        disable_peer_verification(t.ctx);
    } else {
        verify_peer = true;
        if !enable_peer_verification(t.ctx, t.is_client, opts) {
            return false;
        }
    }
    if opts.get("passphrase").is_some() {
        *t.shared.passphrase.borrow_mut() = opts.string("passphrase");
        unsafe {
            sys::SSL_CTX_set_default_passwd_cb_userdata(
                t.ctx,
                Rc::as_ptr(&t.shared) as *mut c_void,
            );
            sys::SSL_CTX_set_default_passwd_cb(t.ctx, Some(passwd_callback));
        }
    }
    let ciphers = opts
        .string("ciphers")
        .map(|c| cstring(&c))
        .unwrap_or_else(|| DEFAULT_STREAM_CIPHERS.to_owned());
    if unsafe { sys::SSL_CTX_set_cipher_list(t.ctx, ciphers.as_ptr()) } != 1 {
        return false;
    }
    if let Some(level) = opts.long(cx.host, "security_level") {
        if !(0..=5).contains(&level) {
            warn(Code::Generic, "Security level must be between 0 and 5");
        }
        unsafe { sys::SSL_CTX_set_security_level(t.ctx, level as c_int) };
    }
    if let Some(protos) = opts.string("alpn_protocols") {
        if !have_tlsext() {
            warn(Code::ProtocolUnsupported, "alpn_protocols support is not compiled into the OpenSSL library against which PHP is linked");
        } else {
            let Some(alpn) = alpn_protos_parse(&protos) else {
                warn(
                    Code::DecodingFailed,
                    "Failed parsing comma-separated TLS ALPN protocol string",
                );
                t.free_ctx();
                return false;
            };
            if t.is_client {
                if unsafe {
                    sys::SSL_CTX_set_alpn_protos(t.ctx, alpn.as_ptr(), alpn.len() as c_uint)
                } != 0
                {
                    warn(
                        Code::DecodingFailed,
                        "Failed setting TLS ALPN protocols, protocol names must not be empty",
                    );
                    t.free_ctx();
                    return false;
                }
            } else {
                *t.shared.alpn.borrow_mut() = alpn;
                unsafe {
                    sys::SSL_CTX_set_alpn_select_cb_php(t.ctx, Some(alpn_callback), ptr::null_mut())
                };
            }
        }
    }
    if !set_local_cert(t.ctx, opts) {
        return false;
    }
    unsafe {
        sys::SSL_CTX_set_options(t.ctx, options);
        sys::SSL_CTX_set_min_proto_version(t.ctx, map_proto_version(min_proto_flag(method_flags)));
        sys::SSL_CTX_set_max_proto_version(t.ctx, map_proto_version(max_proto_flag(method_flags)));
    }
    let done = if t.is_client {
        cx.client_session()
            .and_then(|()| cx.client_psk())
            .and_then(|()| match have_tls13() {
                true => cx.client_early_data(),
                false => Ok(()),
            })
    } else if opts.has_ctx {
        cx.server_session()
            .and_then(|()| cx.server_psk())
            .and_then(|()| match have_tls13() {
                true => cx.server_early_data(),
                false => Ok(()),
            })
            .and_then(|()| match set_server_specific_opts(cx.t.ctx, opts) {
                true => Ok(()),
                false => Err(()),
            })
    } else {
        Ok(())
    };
    if done.is_err() {
        return false;
    }
    cx.t.is_client || !have_tlsext() || enable_server_sni(cx.t, opts, verify_peer)
}

/// What a setup reads of the stream.
struct Io {
    raw: RawFd,
    blocked: bool,
    eof: bool,
}

/// `SSL_new` and what php attaches to the handle; `None` after the warning.
fn new_ssl(t: &mut SslSock) -> bool {
    t.ssl = unsafe { sys::SSL_new(t.ctx) };
    let data = Rc::as_ptr(&t.shared) as *mut c_void;
    if t.ssl.is_null() || unsafe { sys::SSL_set_ex_data(t.ssl, data_index(), data) } == 0 {
        warn(Code::CreateFailed, "SSL handle creation failure");
        t.free_ctx();
        return false;
    }
    true
}

fn set_fd(t: &SslSock, io: &mut Io) {
    if unsafe { sys::SSL_set_fd(t.ssl, io.raw) } == 0 {
        handle_ssl_error(t, io.blocked, &mut io.eof, 0, true, errno());
    }
}

/// `php_openssl_setup_crypto`: 0 or -1. An exception is left with the host.
fn setup_crypto(
    host: &mut dyn Host,
    mut slot: Slot,
    opts: &Opts,
    method: i64,
    session: Option<Session>,
) -> i32 {
    let taken = slot.with(host, |s| {
        let Some(raw) = s.raw_fd() else {
            // a client that was never connected
            let e = crate::main::streams::strerror(libc::EBADF);
            warn(Code::ProtocolError, format!("SSL: {e}"));
            return None;
        };
        let (blocked, persistent) = s
            .sock
            .as_ref()
            .map_or((true, false), |i| (i.blocked, i.persistent));
        let t = s.tls.as_deref_mut()?;
        if !t.ssl.is_null() || t.busy {
            if blocked {
                warn(Code::Generic, "SSL/TLS already set-up for this stream");
                return Some(Err(-1));
            }
            return Some(Err(0));
        }
        let stand_in = SslSock::placeholder(t);
        let io = Io {
            raw,
            blocked,
            eof: s.eof,
        };
        Some(Ok((std::mem::replace(t, stand_in), io, persistent)))
    });
    let (mut t, mut io, persistent) = match taken.flatten() {
        None => return -1,
        Some(Err(r)) => return r,
        Some(Ok(v)) => v,
    };
    super::init();
    unsafe { sys::ERR_clear_error() };
    t.is_client = method & IS_CLIENT != 0;
    let ok = match session.and_then(|s| usable_session(s, &t, persistent)) {
        Some(parent) => share_session(&mut t, &mut io, parent),
        None => {
            let mut cx = Setup {
                host,
                t: &mut t,
                opts,
                persistent,
            };
            let ok = create_ctx(&mut cx, method & !IS_CLIENT) && new_ssl(&mut t);
            if ok {
                set_fd(&t, &mut io);
            }
            ok
        }
    };
    if put_back(host, &mut slot, t, io.eof) && ok {
        0
    } else {
        -1
    }
}

/// Give the stream its session back; `false` if the stream is gone.
fn put_back(host: &mut dyn Host, slot: &mut Slot, t: SslSock, eof: bool) -> bool {
    let mut t = Some(t);
    slot.with(host, |s| {
        s.eof = eof;
        if let Some(there) = s.tls.as_deref_mut().filter(|there| there.busy) {
            *there = t.take().expect("not put back yet");
        }
    });
    t.is_none()
}

/// Whether the session stream's context can be used: `None` after the
/// warning, and the setup goes on with a context of its own.
fn usable_session(session: Session, t: &SslSock, persistent: bool) -> Option<Parent> {
    let (code, msg) = match session {
        Session::NotSsl => (
            Code::SslNotSupported,
            "Supplied session stream must be an SSL enabled stream",
        ),
        Session::Ssl(p) if p.ctx.is_null() => (
            Code::SslNotSupported,
            "Supplied SSL session stream is not set up",
        ),
        Session::Ssl(p) if t.is_client && p.ssl.is_null() => (
            Code::SslNotSupported,
            "Supplied SSL session stream is not initialized",
        ),
        Session::Ssl(p) if persistent && p.callbacks.any() => (
            Code::PersistentNotSupported,
            "Supplied SSL session stream with callbacks is not supported for persistent streams",
        ),
        Session::Ssl(p) => return Some(p),
    };
    warn(code, msg);
    None
}

/// The rest of `php_openssl_setup_crypto` with the context of a session
/// stream.
fn share_session(t: &mut SslSock, io: &mut Io, parent: Parent) -> bool {
    t.free_ctx();
    unsafe { sys::SSL_CTX_up_ref(parent.ctx) };
    t.ctx = parent.ctx;
    *t.shared.alpn.borrow_mut() = parent.alpn;
    *t.shared.callbacks.borrow_mut() = parent.callbacks;
    if !new_ssl(t) {
        return false;
    }
    *t.shared.sni.borrow_mut() = parent.sni;
    set_fd(t, io);
    if t.is_client {
        if unsafe { sys::SSL_copy_session_id(t.ssl, parent.ssl) } != 0 {
            unsafe { sys::SSL_CTX_set_session_cache_mode(t.ctx, sys::SSL_SESS_CACHE_CLIENT) };
        } else {
            warn(
                Code::CreateFailed,
                "SSL session copying failed creation failure",
            );
        }
    }
    true
}

// ---------------------------------------------------------------------------
// the handshake
// ---------------------------------------------------------------------------

/// Peer certificates a handshake read for `capture_peer_cert` /
/// `capture_peer_cert_chain`, owned by the receiver.
#[derive(Default)]
pub struct Captured {
    pub cert: Option<*mut sys::X509>,
    /// `Some(None)`: the chain option was set but there was no chain.
    pub chain: Option<Option<Vec<*mut sys::X509>>>,
}

impl Drop for Captured {
    fn drop(&mut self) {
        unsafe {
            if let Some(c) = self.cert.take() {
                sys::X509_free(c);
            }
            if let Some(Some(chain)) = self.chain.take() {
                for c in chain {
                    sys::X509_free(c);
                }
            }
        }
    }
}

/// `php_openssl_set_blocking`.
fn set_blocking(raw: RawFd, sock: &mut SockInfo, block: bool) -> bool {
    let ok = crate::main::streams::plain_wrapper::set_fd_blocking(raw, block);
    if ok {
        sock.blocked = block;
    }
    ok
}

/// A timeval as php compares it.
fn tv_duration((s, us): (i64, i64)) -> Duration {
    Duration::from_secs(s.max(0) as u64) + Duration::from_micros(us.max(0) as u64)
}

fn tv_positive((s, us): (i64, i64)) -> bool {
    s > 0 || (s == 0 && us > 0)
}

fn tv_left(timeout: (i64, i64), elapsed: Duration) -> (i64, i64) {
    let left = tv_duration(timeout).saturating_sub(elapsed);
    (left.as_secs() as i64, left.subsec_micros() as i64)
}

/// `php_openssl_capture_peer_certs`, the OpenSSL half.
fn capture_peer_certs(t: &SslSock, peer: *mut sys::X509, opts: &Opts, out: &mut Captured) -> bool {
    let mut captured = false;
    if opts.is_true("capture_peer_cert") == Some(true) {
        out.cert = Some(peer);
        captured = true;
    }
    if opts.is_true("capture_peer_cert_chain") == Some(true) {
        let chain = unsafe { sys::SSL_get_peer_cert_chain(t.ssl) } as *const sys::OPENSSL_STACK;
        let n = if chain.is_null() {
            0
        } else {
            unsafe { sys::OPENSSL_sk_num(chain) }
        };
        out.chain = Some((n > 0).then(|| {
            (0..n)
                .map(|i| unsafe {
                    sys::X509_dup(sys::OPENSSL_sk_value(chain, i) as *mut sys::X509)
                })
                .collect()
        }));
    }
    captured
}

/// `php_openssl_init_server_reneg_limit`.
fn init_server_reneg_limit(host: &mut dyn Host, t: &SslSock, opts: &Opts) {
    let limit = opts
        .long(host, "reneg_limit")
        .unwrap_or(DEFAULT_RENEG_LIMIT);
    if limit < 0 {
        return;
    }
    let window = opts
        .long(host, "reneg_window")
        .unwrap_or(DEFAULT_RENEG_WINDOW);
    *t.shared.reneg.borrow_mut() = Some(Reneg {
        prev_handshake: 0,
        limit,
        window,
        tokens: 0.0,
        should_close: false,
        has_callback: opts.get("reneg_limit_callback").is_some(),
        callback_due: false,
    });
    unsafe { sys::SSL_set_info_callback(t.ssl, Some(info_callback)) };
}

/// `php_openssl_enable_client_sni`.
fn enable_client_sni(t: &SslSock, opts: &Opts) {
    if !have_tlsext() || opts.is_true("SNI_enabled") == Some(false) {
        return;
    }
    let name = opts.string("peer_name").or_else(|| t.url_name.clone());
    if let Some(name) = name {
        let c = cstring(&name);
        unsafe { sys::SSL_set_tlsext_host_name(t.ssl, c.as_ptr() as *mut c_char) };
    }
}

/// What a handshake uses of its stream, which it does not borrow.
struct Handshake {
    io: Io,
    timeout: (i64, i64),
    /// The descriptor could be made non-blocking (it always can).
    unblocked: bool,
    /// Whether `blocked` was put back early.
    restored: bool,
}

/// The loop of `php_openssl_enable_crypto`: `SSL_connect`'s result and
/// errno, or `None` when it took too long. `quit` is set when a callback
/// ended the script.
fn handshake(t: &mut SslSock, h: &mut Handshake, quit: &Cell<bool>) -> Option<(c_int, i32)> {
    let raw = h.io.raw;
    let blocked = h.io.blocked;
    let has_timeout = h.unblocked && tv_positive(h.timeout);
    let start = Instant::now();
    loop {
        unsafe { sys::ERR_clear_error() };
        let n = super::with_callbacks(|| callbacks::do_handshake(t));
        let last_errno = errno();
        if quit.get() {
            // after exit() php reports a failure before the script ends; a
            // fatal error does not come back here
            if n <= 0 && callbacks::exited() {
                handle_ssl_error(t, false, &mut h.io.eof, n, false, last_errno);
            }
            return Some((-1, last_errno));
        }
        let elapsed = start.elapsed();
        if has_timeout && elapsed > tv_duration(h.timeout) {
            h.restored = crate::main::streams::plain_wrapper::set_fd_blocking(raw, blocked);
            warn(Code::TimeOut, "SSL: Handshake timed out");
            return None;
        }
        if n > 0 {
            return Some((n, last_errno));
        }
        let is_blocked = blocked && !h.unblocked;
        let (retry, e) = handle_ssl_error(t, is_blocked, &mut h.io.eof, n, blocked, last_errno);
        if !retry {
            return Some((n, e));
        }
        let err = unsafe { sys::SSL_get_error(t.ssl, n) };
        let events = if err == sys::SSL_ERROR_WANT_READ {
            libc::POLLIN | libc::POLLPRI
        } else {
            libc::POLLOUT
        };
        poll_fd(
            raw,
            events,
            has_timeout.then(|| tv_left(h.timeout, elapsed)),
        );
    }
}

/// `php_openssl_enable_crypto`: 1 done, 0 would block, -1 failed. What a
/// callback threw is left with the host, as php's `EG(exception)`; `Err`
/// only when one ended the script. `opts` were read from `ctx`.
fn enable_crypto(
    host: &mut dyn Host,
    mut slot: Slot,
    ctx: Option<&Value>,
    opts: &Opts,
    activate: bool,
) -> Result<(i32, Captured), Thrown> {
    let mut cap = Captured::default();
    let taken = slot.with(host, |s| {
        let raw = s.raw_fd()?;
        let t = s.tls.as_deref_mut()?;
        t.last_status.set(STATUS_NONE);
        if !activate || t.active {
            if !activate && t.active {
                let _op = OpGuard::io(&t.shared);
                super::with_callbacks(|| unsafe { sys::SSL_shutdown(t.ssl) });
                t.active = false;
            }
            return None;
        }
        // (a callback of its handshake asks for another)
        let sock = s.sock.as_mut().filter(|_| !t.ssl.is_null())?;
        let stand_in = SslSock::placeholder(t);
        let t = std::mem::replace(t, stand_in);
        let h = Handshake {
            io: Io {
                raw,
                blocked: sock.blocked,
                eof: s.eof,
            },
            timeout: if t.is_client {
                sock.connect_timeout
            } else {
                sock.timeout.unwrap_or((-1, 0))
            },
            unblocked: false,
            restored: false,
        };
        Some((t, h))
    });
    let Some((mut t, mut h)) = taken.flatten() else {
        return Ok((-1, cap));
    };
    if let Slot::Res(res) = &slot {
        set_stream(&t.shared, res);
    }
    if !t.state_set {
        if t.is_client {
            if callbacks::apply_client_session_data(host, &t, opts).is_err() {
                put_back(host, &mut slot, t, h.io.eof);
                return Ok((-1, cap));
            }
            enable_client_sni(&t, opts);
            unsafe { sys::SSL_set_connect_state(t.ssl) };
        } else {
            init_server_reneg_limit(host, &t, opts);
            unsafe { sys::SSL_set_accept_state(t.ssl) };
        }
        callbacks::start_early_data(&mut t);
        t.state_set = true;
    }
    unsafe { sys::SSL_set_mode(t.ssl, sys::SSL_MODE_RELEASE_BUFFERS) };
    h.unblocked = slot
        .with(host, |s| {
            s.sock
                .as_mut()
                .is_some_and(|sock| set_blocking(h.io.raw, sock, false))
        })
        .unwrap_or(false);
    if h.unblocked {
        let mode = sys::SSL_MODE_ENABLE_PARTIAL_WRITE | sys::SSL_MODE_ACCEPT_MOVING_WRITE_BUFFER;
        unsafe { sys::SSL_set_mode(t.ssl, mode) };
    }
    // What the verify callback reads during the handshake.
    t.shared.set_verify_options(opts);

    let quit = Rc::new(Cell::new(false));
    let (done, thrown) = {
        let _op = OpGuard::handshake();
        ffi::with_host_keep(host, "", || {
            let q = quit.clone();
            ffi::set_stop(move || q.set(true));
            handshake(&mut t, &mut h, &quit)
        })
    };
    let blocked = h.io.blocked;
    slot.with(host, |s| {
        if let Some(sock) = s.sock.as_mut().filter(|sock| sock.blocked != blocked) {
            if h.restored {
                sock.blocked = blocked;
            } else {
                set_blocking(h.io.raw, sock, blocked);
            }
        }
    });
    match thrown {
        Some(e) if !e.is_catchable() => {
            put_back(host, &mut slot, t, h.io.eof);
            return Err(e);
        }
        Some(e) => raise(host, e),
        None => {}
    }
    let Some((mut n, last_errno)) = done else {
        put_back(host, &mut slot, t, h.io.eof);
        return Ok((-1, cap));
    };
    // php reads the options where it needs them: a callback may have asked
    // for a stricter check of the peer.
    let now;
    let mut opts = opts;
    if t.shared.callbacks.borrow().any() {
        now = opts.read_again(host, ctx);
        opts = &now;
        t.shared.set_verify_options(opts);
    }
    let mut captured = false;
    let mut peer = ptr::null_mut();
    if n == 1 {
        peer = unsafe { sys::SSL_get1_peer_certificate(t.ssl) };
        if !peer.is_null() && opts.has_ctx {
            captured = capture_peer_certs(&t, peer, opts, &mut cap);
        }
        if !apply_peer_verification_policy(&t, peer, opts) {
            super::with_callbacks(|| unsafe { sys::SSL_shutdown(t.ssl) });
            n = -1;
        } else {
            t.active = true;
        }
    } else if last_errno == libc::EAGAIN {
        n = 0;
    } else {
        n = -1;
        peer = unsafe { sys::SSL_get1_peer_certificate(t.ssl) };
        if !peer.is_null() && opts.has_ctx {
            captured = capture_peer_certs(&t, peer, opts, &mut cap);
        }
    }
    if !peer.is_null() && !captured {
        unsafe { sys::X509_free(peer) };
    }
    if !put_back(host, &mut slot, t, h.io.eof) {
        n = -1;
    }
    Ok((n, cap))
}

// ---------------------------------------------------------------------------
// I/O
// ---------------------------------------------------------------------------

/// `php_openssl_sockop_read` with the session active: the bytes read,
/// `-1` on a timeout.
pub fn sockop_read(stream: &mut FdStream, buf: &mut [u8], supplemental: bool) -> isize {
    sockop_io(
        stream,
        true,
        buf.as_mut_ptr() as *mut c_void,
        buf.len(),
        supplemental,
    )
}

/// `php_openssl_sockop_write` with the session active: the bytes written,
/// `-1` on a timeout.
pub fn sockop_write(stream: &mut FdStream, buf: &[u8]) -> isize {
    // SSL_write only reads from the buffer
    sockop_io(stream, false, buf.as_ptr() as *mut c_void, buf.len(), false)
}

/// `php_openssl_sockop_io`: `len` bytes at `buf`, written to when `read`.
fn sockop_io(
    stream: &mut FdStream,
    read: bool,
    buf: *mut c_void,
    len: usize,
    supplemental: bool,
) -> isize {
    let Some(raw) = stream.raw_fd() else {
        return -1;
    };
    let mut eof = stream.eof;
    let (Some(t), Some(sock)) = (stream.tls.as_deref_mut(), stream.sock.as_mut()) else {
        return -1;
    };
    let mut retry = !supplemental;
    let began_blocked = sock.blocked;
    let count = len.min(c_int::MAX as usize) as c_int;
    let timeout = (began_blocked && !supplemental).then_some(sock.timeout.unwrap_or((-1, 0)));
    let shared = t.shared.clone();
    let _op = OpGuard::io(&shared);
    if timeout.is_some() || supplemental {
        set_blocking(raw, sock, false);
    }
    let has_timeout = !sock.blocked && timeout.is_some_and(tv_positive);
    let start = Instant::now();
    let mut nr_bytes: c_int;
    loop {
        let elapsed = start.elapsed();
        if has_timeout && elapsed > tv_duration(timeout.unwrap_or_default()) {
            if began_blocked {
                set_blocking(raw, sock, true);
            }
            sock.timed_out = true;
            stream.eof = eof;
            return -1;
        }
        unsafe { sys::ERR_clear_error() };
        t.last_status.set(STATUS_NONE);
        let err_no;
        if read {
            nr_bytes = super::with_callbacks(|| unsafe { sys::SSL_read(t.ssl, buf, count) });
            err_no = errno();
            if let Some(r) = shared
                .reneg
                .borrow_mut()
                .as_mut()
                .filter(|r| r.should_close)
            {
                if r.callback_due {
                    // php calls the callback from the handshake; rhp has no
                    // host here, so the code that ran the read calls it
                    r.callback_due = false;
                    stream
                        .events
                        .push(crate::main::streams::plain_wrapper::NotifyEvent::RenegLimit);
                    break;
                }
                unsafe { libc::shutdown(raw, libc::SHUT_RDWR) };
                nr_bytes = 0;
                eof = true;
                break;
            }
        } else {
            nr_bytes = super::with_callbacks(|| unsafe { sys::SSL_write(t.ssl, buf, count) });
            err_no = errno();
        }
        let left = has_timeout.then(|| tv_left(timeout.unwrap_or_default(), elapsed));
        if nr_bytes <= 0 {
            let err = unsafe { sys::SSL_get_error(t.ssl, nr_bytes) };
            let (r, e) = handle_ssl_error(t, sock.blocked, &mut eof, nr_bytes, false, err_no);
            retry = r;
            if e == libc::EAGAIN && err == sys::SSL_ERROR_WANT_READ && read {
                retry = true;
            }
            if e == libc::EAGAIN && err == sys::SSL_ERROR_WANT_WRITE && !read {
                retry = true;
            }
            if read {
                eof = !retry
                    && err != sys::SSL_ERROR_WANT_READ
                    && err != sys::SSL_ERROR_WANT_WRITE
                    && unsafe { sys::SSL_pending(t.ssl) } == 0;
            }
            if !began_blocked || supplemental {
                break;
            }
            if retry {
                let want_write = err == sys::SSL_ERROR_WANT_WRITE;
                let want_read = err == sys::SSL_ERROR_WANT_READ;
                let events = if (read && want_write) || (!read && !want_read) {
                    libc::POLLOUT | libc::POLLPRI
                } else {
                    libc::POLLIN | libc::POLLPRI
                };
                poll_fd(raw, events, left);
            }
        } else {
            let err = unsafe { sys::SSL_get_error(t.ssl, nr_bytes) };
            if err == sys::SSL_ERROR_NONE {
                break;
            }
            if began_blocked {
                let events = if (read && err == sys::SSL_ERROR_WANT_WRITE)
                    || (!read && err != sys::SSL_ERROR_WANT_READ)
                {
                    libc::POLLOUT | libc::POLLPRI
                } else {
                    libc::POLLIN | libc::POLLPRI
                };
                poll_fd(raw, events, left);
            } else if err == sys::SSL_ERROR_WANT_READ {
                t.last_status.set(STATUS_WANT_READ);
            } else if err == sys::SSL_ERROR_WANT_WRITE {
                t.last_status.set(STATUS_WANT_WRITE);
            }
        }
        if !retry {
            break;
        }
    }
    // A read after consuming buffered data that found nothing waits for
    // nothing.
    if read && supplemental && nr_bytes <= 0 && t.last_status.get() == STATUS_WANT_READ {
        t.last_status.set(STATUS_NONE);
    }
    if began_blocked {
        set_blocking(raw, sock, true);
    }
    stream.eof = eof;
    nr_bytes.max(0) as isize
}

impl SslSock {
    /// The `reneg_limit_callback` answered: keep the connection (true), or
    /// close it as php does when the rate limit is exceeded.
    pub fn reneg_answered(&mut self, keep: bool) -> bool {
        let mut r = self.shared.reneg.borrow_mut();
        let Some(r) = r.as_mut() else {
            return true;
        };
        r.should_close = !keep;
        keep
    }

    /// `PHP_STREAM_OPTION_CHECK_LIVENESS` with a zero timeout (what `feof`
    /// asks) on an active session.
    pub fn alive(&self, raw: RawFd, sock: &SockInfo) -> bool {
        if poll_fd(raw, libc::POLLIN | libc::POLLPRI, Some((0, 0))) <= 0 {
            return true;
        }
        let began_blocked = sock.blocked;
        if began_blocked {
            crate::main::streams::plain_wrapper::set_fd_blocking(raw, false);
        }
        let mut b = 0u8;
        let _op = OpGuard::io(&self.shared);
        let n = super::with_callbacks(|| unsafe {
            sys::SSL_peek(self.ssl, &mut b as *mut u8 as *mut c_void, 1)
        });
        let alive = if n <= 0 {
            match unsafe { sys::SSL_get_error(self.ssl, n) } {
                sys::SSL_ERROR_SYSCALL => errno() == libc::EAGAIN,
                sys::SSL_ERROR_WANT_READ | sys::SSL_ERROR_WANT_WRITE => true,
                _ => false,
            }
        } else {
            true
        };
        if began_blocked {
            crate::main::streams::plain_wrapper::set_fd_blocking(raw, true);
        }
        alive
    }

    /// The `crypto` array of `stream_get_meta_data`.
    pub fn meta(&self) -> Value {
        let mut a = PhpArray::new();
        let put = |a: &mut PhpArray, k: &str, v: Value| {
            a.insert(ArrayKey::from_bytes(k.as_bytes()), v);
        };
        let proto = match unsafe { sys::SSL_version(self.ssl) } {
            sys::TLS1_3_VERSION if have_tls13() => "TLSv1.3",
            sys::TLS1_2_VERSION if have_tls12() => "TLSv1.2",
            sys::TLS1_1_VERSION if have_tls11() => "TLSv1.1",
            sys::TLS1_VERSION => "TLSv1",
            sys::SSL3_VERSION if have_ssl3() => "SSLv3",
            _ => "UNKNOWN",
        };
        let cipher = unsafe { sys::SSL_get_current_cipher(self.ssl) };
        put(&mut a, "protocol", Value::str(proto));
        put(
            &mut a,
            "cipher_name",
            Value::str(cstr_bytes(unsafe { sys::SSL_CIPHER_get_name(cipher) })),
        );
        put(
            &mut a,
            "cipher_bits",
            Value::Int(unsafe { sys::SSL_CIPHER_get_bits(cipher, ptr::null_mut()) } as i64),
        );
        put(
            &mut a,
            "cipher_version",
            Value::str(cstr_bytes(unsafe { sys::SSL_CIPHER_get_version(cipher) })),
        );
        put(
            &mut a,
            "session_reused",
            Value::Bool(unsafe { sys::SSL_session_reused(self.ssl) } != 0),
        );
        if let Some(status) = callbacks::early_data_status(self) {
            put(&mut a, "early_data", Value::str(status));
        }
        if have_tlsext() {
            let mut p: *const c_uchar = ptr::null();
            let mut len: c_uint = 0;
            unsafe { sys::SSL_get0_alpn_selected(self.ssl, &mut p, &mut len) };
            if !p.is_null() {
                let proto = unsafe { std::slice::from_raw_parts(p, len as usize) };
                put(&mut a, "alpn_protocol", Value::str(proto));
            }
        }
        Value::Array(a)
    }
}

/// `php_openssl_get_url_name`: the host of the transport address (after
/// `proto://`), trailing dots dropped.
pub fn url_name(
    host: &mut dyn crate::Host,
    parser: &dyn UriParser,
    resource: &[u8],
) -> Option<Vec<u8>> {
    let mut host = uri::parse_to_struct(host, parser, resource)?.host?;
    while host.last() == Some(&b'.') {
        host.pop();
    }
    (!host.is_empty()).then_some(host)
}

// ---------------------------------------------------------------------------
// the host side
// ---------------------------------------------------------------------------

/// The `ssl` options of the context `ctx` (none: a stream without one).
pub(crate) fn stream_opts(host: &dyn Host, ctx: Option<&Value>) -> Opts {
    match ctx {
        Some(c) => Opts::new(true, &host.stream_context_options(c)),
        None => Opts::default(),
    }
}

/// `php_openssl_capture_peer_certs`, the php half: what the handshake
/// captured becomes `peer_certificate` / `peer_certificate_chain` options of
/// the context.
pub(crate) fn store_captured(
    host: &mut dyn Host,
    ctx: Option<&Value>,
    mut cap: Captured,
) -> Result<(), Thrown> {
    let Some(ctx) = ctx else {
        return Ok(());
    };
    if let Some(c) = cap.cert.take() {
        let obj = super::cert_object(host, c)?;
        host.stream_context_set_option(ctx, b"ssl", b"peer_certificate", obj);
    }
    if let Some(chain) = cap.chain.take() {
        let v = match chain {
            Some(list) => {
                let mut a = PhpArray::new();
                let mut rest = list.into_iter();
                while let Some(c) = rest.next() {
                    match super::cert_object(host, c) {
                        Ok(o) => a.push(o),
                        Err(e) => {
                            for c in rest {
                                unsafe { sys::X509_free(c) };
                            }
                            return Err(e);
                        }
                    }
                }
                Value::Array(a)
            }
            None => Value::Null,
        };
        host.stream_context_set_option(ctx, b"ssl", b"peer_certificate_chain", v);
    }
    Ok(())
}

/// A stream with php's openssl socket ops: tcp and the TLS transports.
pub(crate) fn has_tls_ops(f: &FdStream) -> bool {
    f.sock().is_some_and(|s| s.stream_type == "tcp_socket/ssl")
}

/// `php_stream_xport_crypto_setup` on a stream resource: 0, -1, or -2 when
/// the stream has no TLS ops.
pub(crate) fn crypto_setup(
    host: &mut dyn Host,
    fname: &str,
    res: &Value,
    method: i64,
    session: Option<&Value>,
) -> Result<i32, Thrown> {
    let ctx = host.stream_context_of(res);
    let opts = stream_opts(host, ctx.as_ref());
    let session = session.map(|s| session_stream(host, s));
    let supported = with_tls(host, res);
    let r = supported.then(|| setup_crypto(host, Slot::Res(res), &opts, method, session));
    crate::flush_stream_diags(host, fname)?;
    match r {
        Some(r) => Ok(r),
        None => {
            crate::warn(host, fname, "This stream does not support SSL/crypto")?;
            Ok(-2)
        }
    }
}

/// Whether the stream `res` has the TLS ops; it then has their state too.
fn with_tls(host: &mut dyn Host, res: &Value) -> bool {
    match host.stream_fd_mut(res) {
        Some(f) if has_tls_ops(f) => {
            if f.tls.is_none() {
                f.tls = Some(Box::new(SslSock::new(false, 0, None)));
            }
            true
        }
        _ => false,
    }
}

/// `php_stream_xport_crypto_enable` on a stream resource.
pub(crate) fn crypto_enable(
    host: &mut dyn Host,
    fname: &str,
    res: &Value,
    activate: bool,
) -> Result<i32, Thrown> {
    let ctx = host.stream_context_of(res);
    let opts = stream_opts(host, ctx.as_ref());
    if !with_tls(host, res) {
        crate::warn(host, fname, "This stream does not support SSL/crypto")?;
        return Ok(-2);
    }
    let (n, cap) = enable_crypto(host, Slot::Res(res), ctx.as_ref(), &opts, activate)?;
    store_captured(host, ctx.as_ref(), cap)?;
    crate::flush_stream_diags(host, fname)?;
    Ok(n)
}

/// `stream_socket_get_crypto_status(resource $stream): int`.
fn fn_stream_socket_get_crypto_status(
    host: &mut dyn Host,
    args: &[Value],
) -> Result<Value, Thrown> {
    let fname = "stream_socket_get_crypto_status";
    let (res, _) = crate::ext::standard::file::stream_param(host, args, 0, fname, "stream")?;
    FdStream::run_tls_callbacks(host, &res)?;
    let status = match host.stream_fd_mut(&res) {
        Some(f) if has_tls_ops(f) => {
            Some(f.tls.as_ref().map_or(STATUS_NONE, |t| t.last_status.get()))
        }
        _ => None,
    };
    if status.is_none() {
        let msg = "This stream does not support SSL/crypto";
        let e = StreamError::warning(Code::SslNotSupported, OF_STREAM, msg);
        stream_errors::add(host, fname, e)?;
    }
    Ok(Value::Int(status.unwrap_or(STATUS_NONE)))
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[(
            "stream_socket_get_crypto_status",
            fn_stream_socket_get_crypto_status,
        )],
    );
}

/// Register a stream that has no resource yet, for the callbacks of its
/// handshake: `$stream` is the resource the builtin will return. A closed
/// stand-in takes the stream's place with the caller; [`take_back`] swaps
/// them again. `None` when it could not be registered.
fn lend(host: &mut dyn Host, stream: &mut FdStream, ctx: Option<&Value>) -> Option<Value> {
    if let Some(res) = stream.tls.as_deref_mut().and_then(|t| t.registered.take()) {
        // by an earlier handshake or read: the stand-in is in the slot
        std::mem::swap(host.stream_fd_mut(&res)?, stream);
        return Some(res);
    }
    let stand_in = FdStream::new_socket(None, SockInfo::new("generic_socket", None));
    let stream = std::mem::replace(stream, stand_in);
    host.stream_insert_fd(stream, ctx.cloned())
}

/// The end of [`lend`]: whether the stream is still there.
fn take_back(host: &mut dyn Host, stream: &mut FdStream, res: Value) -> bool {
    match host.stream_fd_mut(&res) {
        Some(slot) => std::mem::swap(slot, stream),
        None => return false,
    }
    match stream.tls.as_deref_mut() {
        Some(t) => t.registered = Some(res),
        None => return false,
    }
    true
}

/// The TLS half of a stream the VM or a builtin holds.
impl FdStream {
    /// Whether a read left callbacks for [`FdStream::run_tls_callbacks`].
    pub fn tls_callbacks_due(&self) -> bool {
        let due = |t: &SslSock| !t.shared.deferred.borrow().is_empty();
        self.tls.as_deref().is_some_and(due)
    }

    /// The callbacks a read (or write) of this stream could not make, as
    /// `(queue, callbacks)`.
    fn take_tls_callbacks(&mut self) -> Option<(Vec<Deferred>, Rc<Callbacks>)> {
        let sh = &self.tls.as_deref()?.shared;
        let queue = std::mem::take(&mut *sh.deferred.borrow_mut());
        let cbs = sh.callbacks.borrow().clone();
        (!queue.is_empty()).then_some((queue, cbs))
    }

    /// Call `session_new_cb` for the tickets that came with reads of the
    /// stream `res`, and `session_remove_cb` for the sessions OpenSSL dropped
    /// during one. php calls them from the read itself.
    pub fn run_tls_callbacks(host: &mut dyn Host, res: &Value) -> Result<(), Thrown> {
        let due = host
            .stream_fd_mut(res)
            .and_then(FdStream::take_tls_callbacks);
        match due {
            Some((queue, cbs)) => callbacks::run_deferred(host, res, queue, &cbs),
            None => Ok(()),
        }
    }

    /// [`FdStream::run_tls_callbacks`] for a stream not registered (the http
    /// wrapper's while it reads the response).
    pub fn run_own_tls_callbacks(
        &mut self,
        host: &mut dyn Host,
        ctx: Option<&Value>,
    ) -> Result<(), Thrown> {
        let Some((queue, cbs)) = self.take_tls_callbacks() else {
            return Ok(());
        };
        let Some(res) = lend(host, self, ctx) else {
            return Ok(());
        };
        let r = callbacks::run_deferred(host, &res, queue, &cbs);
        take_back(host, self, res);
        r
    }

    /// The resource the callbacks of this stream were given before it had
    /// one, for the host to register the stream as.
    pub fn take_tls_resource(&mut self) -> Option<Value> {
        self.tls.as_deref_mut()?.registered.take()
    }

    /// Whether [`FdStream::take_tls_resource`] has one: the stream's
    /// resource id is spent.
    pub fn has_tls_resource(&self) -> bool {
        self.tls.as_deref().is_some_and(|t| t.registered.is_some())
    }

    /// The resource [`FdStream::take_tls_resource`] has.
    pub fn tls_resource(&self) -> Option<Value> {
        self.tls.as_deref()?.registered.clone()
    }

    /// The function that opened this stream ends with an exception. Its
    /// callbacks were given a resource that PHP code may still hold: the
    /// stream itself with `keep` (php had it as the return value), or a
    /// closed one (php closed the stream).
    pub fn abandon(mut self, host: &mut dyn Host, keep: bool) {
        let Some(res) = self.take_tls_resource() else {
            return;
        };
        if keep {
            if let Some(slot) = host.stream_fd_mut(&res) {
                *slot = self;
            }
        } else {
            drop(self);
            host.stream_close(&res);
        }
    }

    /// The LISTEN half of `php_openssl_sockop_set_option`: a TLS server that
    /// caches sessions or takes early data creates its context at once, for
    /// the clients it accepts to share. `false` is a failure.
    pub fn crypto_listen(&mut self, host: &mut dyn Host, ctx: Option<&Value>) -> bool {
        let opts = stream_opts(host, ctx);
        let persistent = self.sock().is_some_and(|s| s.persistent);
        let Some(t) = self.tls.as_deref_mut().filter(|t| t.enable_on_connect) else {
            return true;
        };
        if !callbacks::wants_shared_ctx(host, &opts) {
            return true;
        }
        unsafe { sys::ERR_clear_error() };
        let method = t.method & !IS_CLIENT;
        let mut cx = Setup {
            host,
            t,
            opts: &opts,
            persistent,
        };
        create_ctx(&mut cx, method)
    }

    /// Setup and enable on a client the server `server` accepted, with the
    /// server's context if it has one: whether both worked.
    pub fn crypto_accept(
        &mut self,
        host: &mut dyn Host,
        server: &Value,
        ctx: Option<&Value>,
        method: i64,
    ) -> Result<bool, Thrown> {
        let session = match session_stream(host, server) {
            Session::Ssl(p) if !p.ctx.is_null() => Some(Session::Ssl(p)),
            _ => None,
        };
        let opts = stream_opts(host, ctx);
        connect(host, self, ctx, &opts, method, session)
    }
}

/// Setup and enable on a stream not yet registered. An exception is left
/// with the host, as php's `EG(exception)`: warnings may follow.
fn connect(
    host: &mut dyn Host,
    stream: &mut FdStream,
    ctx: Option<&Value>,
    opts: &Opts,
    method: i64,
    session: Option<Session>,
) -> Result<bool, Thrown> {
    if setup_crypto(host, Slot::Own(stream), opts, method, session) < 0 {
        return Ok(false);
    }
    let calls = |t: &SslSock| t.shared.callbacks.borrow().any();
    let (n, cap) = if stream.tls.as_deref().is_some_and(calls) {
        let Some(res) = lend(host, stream, ctx) else {
            return Ok(false);
        };
        let r = enable_crypto(host, Slot::Res(&res), ctx, opts, true);
        let there = take_back(host, stream, res.clone());
        if !there || !matches!(r, Ok((0.., _))) {
            // php closes the stream it had allocated
            host.stream_close(&res);
        }
        r?
    } else {
        enable_crypto(host, Slot::Own(stream), ctx, opts, true)?
    };
    store_captured(host, ctx, cap)?;
    Ok(n >= 0)
}

/// Setup and enable on a stream not yet registered (a connect with
/// `enable_on_connect`, an accepted client): whether both worked.
pub(crate) fn crypto_on_connect(
    host: &mut dyn Host,
    stream: &mut FdStream,
    ctx: Option<&Value>,
    method: i64,
) -> Result<bool, Thrown> {
    let opts = stream_opts(host, ctx);
    // the CONNECT of a TLS transport; php_stream_from_zval_no_verify: anything
    // but a stream is no session
    let connects = stream.tls.as_deref().is_some_and(|t| t.enable_on_connect);
    let session = match opts.get("session_stream").filter(|_| connects) {
        Some(v) if host.stream_is_open(&v) => Some(session_stream(host, &v)),
        _ => None,
    };
    connect(host, stream, ctx, &opts, method, session)
}

/// Setup and enable with options given rather than read from the context
/// (captured certificates still go to `ctx`).
pub(crate) fn crypto_with_opts(
    host: &mut dyn Host,
    stream: &mut FdStream,
    ctx: &Value,
    opts: &Opts,
    method: i64,
) -> Result<bool, Thrown> {
    if stream.tls.is_none() {
        stream.tls = Some(Box::new(SslSock::new(false, 0, None)));
    }
    let ctx = (!matches!(ctx, Value::Null)).then_some(ctx);
    connect(host, stream, ctx, opts, method, None)
}

/// What php's openssl socket factory makes of transport `proto`:
/// `(enable_on_connect, crypto method)`, or `Err(())` once it warned (the
/// factory fails). `None` for a transport it does not register.
pub(crate) fn transport(proto: &[u8], opts: &Opts) -> Option<Result<(bool, i64), ()>> {
    // php_openssl_get_crypto_method
    let ctx_method = |default: i64| {
        opts.get("crypto_method")
            .map_or(default, |m| conv::to_int(&m) | IS_CLIENT)
    };
    let missing = |name: &str| {
        warn(
            Code::ProtocolUnsupported,
            format!(
            "{name} support is not compiled into the OpenSSL library against which PHP is linked"
        ),
        );
        Some(Err(()))
    };
    match proto {
        b"tcp" => Some(Ok((false, 0))),
        b"ssl" | b"tls" => Some(Ok((true, ctx_method(TLS_ANY_CLIENT)))),
        b"sslv3" if have_ssl3() => Some(Ok((true, SSLV3_CLIENT))),
        b"tlsv1.0" => Some(Ok((true, TLS1_0_CLIENT))),
        b"tlsv1.1" if have_tls11() => Some(Ok((true, TLS1_1_CLIENT))),
        b"tlsv1.1" => missing("TLSv1.1"),
        b"tlsv1.2" if have_tls12() => Some(Ok((true, TLS1_2_CLIENT))),
        b"tlsv1.2" => missing("TLSv1.2"),
        b"tlsv1.3" if have_tls13() => Some(Ok((true, TLS1_3_CLIENT))),
        b"tlsv1.3" => missing("TLSv1.3"),
        _ => None,
    }
}

/// `stream_get_transports()` past the plain socket ones.
pub(crate) fn transport_names() -> Vec<&'static str> {
    let mut v = vec!["ssl"];
    if have_ssl3() {
        v.push("sslv3");
    }
    v.extend(["tls", "tlsv1.0", "tlsv1.1", "tlsv1.2", "tlsv1.3"]);
    v
}

#[cfg(test)]
mod tests;
