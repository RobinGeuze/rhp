//! TLS sessions, pre-shared keys and early data: the `session_*`, `psk_*`
//! and `early_data*` options of xp_ssl.c and the PHP callbacks behind them.
//!
//! OpenSSL calls them in the middle of a handshake, and php runs the PHP
//! code there and then. So does rhp: [`super::enable_crypto`] owns the
//! session while it runs and borrows neither the stream nor the host, so the
//! code may use the stream (or try to close it) as php's may. What it throws
//! is kept until the handshake has returned (`ffi::with_host_keep`), and no
//! further callback runs meanwhile, as none does in php while
//! `EG(exception)` is set.
//!
//! A read is different: the VM lends the stream out without a host. A
//! session ticket that arrives with it (TLS 1.3 sends them after the
//! handshake) or a session OpenSSL drops is kept in [`Shared::deferred`]
//! for the code that ran the read to deliver
//! ([`FdStream::run_tls_callbacks`]).
//!
//! PHP code can see that difference. Such a callback runs when the read
//! ends, so one that waits for data that does not come calls it only after
//! its timeout; shutting the stream down or throwing no longer stops the
//! read; and `stream_get_meta_data()` shows the stream as after the read.
//! An https:// stream has its status line (or headers) read by then. The
//! peer has been verified before in either case.

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_void};
use std::ptr;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;

use rhp_values::{ArrayKey, PhpStr, ResourceData, Thrown, Value};

use super::super::session::{self, SessionRef, PSK_MAX_IDENTITY_LEN};
use super::super::sys;
use super::{shared_of, warn, Opts, Shared, SslSock};
use crate::ext::libxml::ffi;
use crate::main::streams::stream_errors::Code;
use crate::Host;

/// `PHP_OPENSSL_EARLY_DATA_CHUNK`.
const EARLY_DATA_CHUNK: usize = 16384;

/// The PHP callbacks of a session: php's `session_callbacks`,
/// `psk_callbacks` and `early_data_callbacks`, shared by the streams that
/// share an `SSL_CTX`.
#[derive(Clone, Default)]
pub(super) struct Callbacks {
    session_new: Option<Value>,
    session_get: Option<Value>,
    session_remove: Option<Value>,
    psk_client: Option<Value>,
    psk_server: Option<Value>,
    early_data: Option<Value>,
}

impl Callbacks {
    pub fn any(&self) -> bool {
        self.session_new.is_some()
            || self.session_get.is_some()
            || self.session_remove.is_some()
            || self.psk_client.is_some()
            || self.psk_server.is_some()
            || self.early_data.is_some()
    }
}

/// A callback OpenSSL made while no host was reachable.
pub(super) enum Deferred {
    /// `session_new_cb` with this session.
    New(SessionRef),
    /// This `session_remove_cb` of the stream that created the context.
    Removed {
        cb: Value,
        stream: Weak<ResourceData>,
        id: Vec<u8>,
    },
}

/// php's `early_data_state`.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum EarlyState {
    None,
    Active,
    Done,
}

// ---------------------------------------------------------------------------
// the running operation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Op {
    /// No operation (a session freed with its stream): nobody to call.
    None,
    /// A handshake inside `ffi::with_host_keep`.
    Handshake,
    /// Reading or writing the stream of this state, without a host.
    Io(*const Shared),
}

thread_local! {
    static OP: Cell<Op> = const { Cell::new(Op::None) };
}

/// Restores the operation an inner one interrupted.
pub(super) struct OpGuard(Op);

impl OpGuard {
    fn enter(op: Op) -> OpGuard {
        OpGuard(OP.with(|o| o.replace(op)))
    }
    pub fn handshake() -> OpGuard {
        OpGuard::enter(Op::Handshake)
    }
    pub fn io(sh: &Shared) -> OpGuard {
        OpGuard::enter(Op::Io(sh))
    }
}

impl Drop for OpGuard {
    fn drop(&mut self) {
        let _ = OP.try_with(|o| o.set(self.0));
    }
}

fn op() -> Op {
    OP.try_with(Cell::get).unwrap_or(Op::None)
}

// ---------------------------------------------------------------------------
// calling PHP
// ---------------------------------------------------------------------------

/// `zend_throw_error` and its kin outside a callback: `EG(exception)`, with
/// the one already there as its previous. The C code carries on; the VM
/// throws it when the builtin returns.
pub(super) fn raise(host: &mut dyn Host, t: Thrown) {
    let t = match host.take_pending_throw() {
        Some(prev) => host.chain_thrown(t, prev),
        None => t,
    };
    host.set_pending_throw(t);
}

fn raise_value_error(host: &mut dyn Host, msg: &str) {
    raise(host, Thrown::error("ValueError", msg));
}

/// The same inside a callback: thrown once the handshake has returned.
fn stash_error(class: &'static str, msg: String) {
    ffi::stash(Thrown::error(class, msg));
}

/// `zend_call_known_fcc` on a stream that must not be closed meanwhile
/// (`PHP_STREAM_FLAG_NO_FCLOSE`; php leaves it out around some of the
/// callbacks, where closing the stream then frees what OpenSSL still uses).
fn invoke(
    host: &mut dyn Host,
    res: &Value,
    cb: &Value,
    arg: Option<Value>,
) -> Result<Value, Thrown> {
    let mut args = vec![res.clone()];
    args.extend(arg);
    let was = host.stream_no_fclose(res, true);
    let r = host.call_callable(cb, &args);
    host.stream_no_fclose(res, was);
    r
}

/// Call `cb` from a callback OpenSSL made during a handshake. `None` is
/// php's undefined return value: it threw, something had already been
/// thrown, or there is nobody to call.
fn call(stream: &RefCell<Weak<ResourceData>>, cb: &Value, arg: Option<Value>) -> Option<Value> {
    if !matches!(op(), Op::Handshake) || ffi::aborted() {
        return None;
    }
    let res = Value::Resource(stream.borrow().upgrade()?);
    ffi::call_host(|host| invoke(host, &res, cb, arg))
}

/// `php_openssl_call_psk_cb`: `Err` for FAILURE, `Ok(None)` for null.
fn call_psk(sh: &Shared, cb: &Value, identity: Option<&[u8]>) -> Result<Option<Value>, ()> {
    let r = call(&sh.stream, cb, identity.map(Value::str)).ok_or(())?;
    match rhp_values::ops::deref(&r) {
        Value::Null => Ok(None),
        v if ffi::call_host(|host| Ok(session::is_psk(host, &v))) == Some(true) => Ok(Some(v)),
        _ => {
            let msg = "PSK callback must return Openssl\\Psk or null";
            stash_error("TypeError", msg.into());
            Err(())
        }
    }
}

/// `php_openssl_psk_get_psk`.
fn psk_key(psk: &Value) -> Option<PhpStr> {
    ffi::call_host(|host| session::psk_prop(host, psk, "psk")).flatten()
}

/// `php_openssl_psk_get_psk` and `_get_identity`: php reads both first, so
/// one error may have the other as its previous.
fn psk_key_and_identity(psk: &Value) -> (Option<PhpStr>, Option<PhpStr>) {
    ffi::call_host(|host| {
        let key = session::psk_prop(host, psk, "psk");
        let identity = session::psk_prop(host, psk, "identity");
        match (key, identity) {
            (Err(first), Err(t)) => Err(host.chain_thrown(t, first)),
            (key, identity) => Ok((key?, identity?)),
        }
    })
    .unwrap_or_default()
}

/// `GET_VER_OPT` in `verify_callback`: a callback may have changed the
/// options since the handshake began. Without a resource none has run.
pub(super) fn read_verify_options(sh: &Shared) {
    if !matches!(op(), Op::Handshake) || !sh.callbacks.borrow().any() {
        return;
    }
    let Some(res) = sh.stream.borrow().upgrade() else {
        return;
    };
    ffi::call_host(|host| {
        let ctx = host.stream_context_of(&Value::Resource(res));
        sh.set_verify_options(&super::stream_opts(host, ctx.as_ref()));
        Ok(())
    });
}

/// Whether the callback that ended the script did so with `exit`.
pub(super) fn exited() -> bool {
    ffi::call_host(|host| Ok(!host.unclean_shutdown())) == Some(true)
}

const NO_IDENTITY: &str = "Client PSK callback must return Openssl\\Psk with a non-null identity";

// ---------------------------------------------------------------------------
// TLS 1.2 PSK
// ---------------------------------------------------------------------------

/// `php_openssl_psk_client_cb`.
extern "C" fn psk_client_cb(
    ssl: *mut sys::SSL,
    _hint: *const c_char,
    identity_out: *mut c_char,
    max_identity_len: c_uint,
    psk_out: *mut c_uchar,
    max_psk_len: c_uint,
) -> c_uint {
    super::super::guard(0, || {
        let Some(sh) = shared_of(ssl) else { return 0 };
        let cbs = sh.callbacks.borrow().clone();
        let Some(cb) = &cbs.psk_client else { return 0 };
        let Ok(Some(result)) = call_psk(sh, cb, None) else {
            return 0;
        };
        let (Some(psk), identity) = psk_key_and_identity(&result) else {
            return 0;
        };
        let Some(identity) = identity else {
            stash_error("ValueError", NO_IDENTITY.into());
            return 0;
        };
        // What the callback returned must fit the buffers.
        if identity.len() >= max_identity_len as usize {
            let msg = format!("PSK identity must be shorter than {max_identity_len} bytes");
            stash_error("ValueError", msg);
            return 0;
        }
        if psk.len() > max_psk_len as usize {
            let msg = format!("PSK key must not exceed {max_psk_len} bytes");
            stash_error("ValueError", msg);
            return 0;
        }
        unsafe {
            let out = identity_out.cast::<u8>();
            ptr::copy_nonoverlapping(identity.as_bytes().as_ptr(), out, identity.len());
            *out.add(identity.len()) = 0;
            ptr::copy_nonoverlapping(psk.as_bytes().as_ptr(), psk_out, psk.len());
        }
        psk.len() as c_uint
    })
}

/// `php_openssl_psk_server_cb`.
extern "C" fn psk_server_cb(
    ssl: *mut sys::SSL,
    identity: *const c_char,
    psk_out: *mut c_uchar,
    max_psk_len: c_uint,
) -> c_uint {
    super::super::guard(0, || {
        let Some(sh) = shared_of(ssl) else { return 0 };
        let cbs = sh.callbacks.borrow().clone();
        let Some(cb) = &cbs.psk_server else { return 0 };
        if unsafe { sys::SSL_version(ssl) } >= sys::TLS1_3_VERSION || identity.is_null() {
            return 0;
        }
        let identity = super::cstr_bytes(identity);
        let Ok(Some(result)) = call_psk(sh, cb, Some(&identity)) else {
            return 0;
        };
        let Some(psk) = psk_key(&result) else {
            return 0;
        };
        if psk.len() > max_psk_len as usize {
            let msg = format!("PSK key must not exceed {max_psk_len} bytes");
            stash_error("ValueError", msg);
            return 0;
        }
        unsafe { ptr::copy_nonoverlapping(psk.as_bytes().as_ptr(), psk_out, psk.len()) };
        psk.len() as c_uint
    })
}

// ---------------------------------------------------------------------------
// TLS 1.3 PSK
// ---------------------------------------------------------------------------

/// `php_openssl_psk_build_session`: a session usable as an external PSK.
fn psk_build_session(ssl: *mut sys::SSL, psk: &[u8], md: *const sys::EVP_MD) -> Option<SessionRef> {
    const AES128_GCM_SHA256: [u8; 2] = [0x13, 0x01];
    const AES256_GCM_SHA384: [u8; 2] = [0x13, 0x02];
    unsafe {
        let mut cipher = sys::SSL_CIPHER_find(ssl, AES128_GCM_SHA256.as_ptr());
        if cipher.is_null() {
            return None;
        }
        if !md.is_null() && sys::SSL_CIPHER_get_handshake_digest(cipher) != md {
            cipher = sys::SSL_CIPHER_find(ssl, AES256_GCM_SHA384.as_ptr());
            if cipher.is_null() || sys::SSL_CIPHER_get_handshake_digest(cipher) != md {
                return None;
            }
        }
        let sess = SessionRef::own(sys::SSL_SESSION_new())?;
        if sys::SSL_SESSION_set1_master_key(sess.ptr(), psk.as_ptr(), psk.len()) == 0
            || sys::SSL_SESSION_set_cipher(sess.ptr(), cipher) == 0
            || sys::SSL_SESSION_set_protocol_version(sess.ptr(), sys::TLS1_3_VERSION) == 0
        {
            return None;
        }
        // 0-RTT with the key, if the server takes any (0 on a client)
        let max_early_data = sys::SSL_get_max_early_data(ssl);
        if max_early_data > 0 {
            sys::SSL_SESSION_set_max_early_data(sess.ptr(), max_early_data);
        }
        Some(sess)
    }
}

/// `php_openssl_psk_use_session_cb`.
unsafe extern "C" fn psk_use_session_cb(
    ssl: *mut sys::SSL,
    md: *const sys::EVP_MD,
    id: *mut *const c_uchar,
    idlen: *mut usize,
    sess: *mut *mut sys::SSL_SESSION,
) -> c_int {
    unsafe {
        *id = ptr::null();
        *idlen = 0;
        *sess = ptr::null_mut();
    }
    super::super::guard(0, || {
        let Some(sh) = shared_of(ssl) else { return 1 };
        let cbs = sh.callbacks.borrow().clone();
        let Some(cb) = &cbs.psk_client else { return 1 };
        let result = match call_psk(sh, cb, None) {
            Err(()) => return 0,
            // refused: go on without a PSK
            Ok(None) => return 1,
            Ok(Some(v)) => v,
        };
        let (Some(psk), identity) = psk_key_and_identity(&result) else {
            return 0;
        };
        let Some(identity) = identity else {
            stash_error("ValueError", NO_IDENTITY.into());
            return 0;
        };
        let Some(session) = psk_build_session(ssl, psk.as_bytes(), md) else {
            // The server's digest may be one the key cannot be used with.
            return (!md.is_null()) as c_int;
        };
        if identity.len() > PSK_MAX_IDENTITY_LEN {
            let msg = format!("PSK identity must not exceed {PSK_MAX_IDENTITY_LEN} bytes");
            stash_error("ValueError", msg);
            return 0;
        }
        // OpenSSL reads the identity after this callback has returned.
        let mut buf = sh.psk_identity.borrow_mut();
        let buf = buf.get_or_insert_with(|| Box::new([0; PSK_MAX_IDENTITY_LEN]));
        buf[..identity.len()].copy_from_slice(identity.as_bytes());
        unsafe {
            *id = buf.as_ptr();
            *idlen = identity.len();
            *sess = session.release();
        }
        1
    })
}

/// `php_openssl_psk_find_session_cb`.
unsafe extern "C" fn psk_find_session_cb(
    ssl: *mut sys::SSL,
    identity: *const c_uchar,
    identity_len: usize,
    sess: *mut *mut sys::SSL_SESSION,
) -> c_int {
    unsafe { *sess = ptr::null_mut() };
    super::super::guard(0, || {
        let Some(sh) = shared_of(ssl) else { return 1 };
        let cbs = sh.callbacks.borrow().clone();
        let Some(cb) = &cbs.psk_server else { return 1 };
        let result = match call_psk(sh, cb, Some(bytes(identity, identity_len))) {
            Err(()) => return 0,
            // an unknown identity: the handshake goes on without it
            Ok(None) => return 1,
            Ok(Some(v)) => v,
        };
        let Some(psk) = psk_key(&result) else {
            return 0;
        };
        let Some(session) = psk_build_session(ssl, psk.as_bytes(), ptr::null()) else {
            return 0;
        };
        unsafe { *sess = session.release() };
        1
    })
}

fn bytes<'a>(p: *const c_uchar, len: usize) -> &'a [u8] {
    if p.is_null() || len == 0 {
        return b"";
    }
    unsafe { std::slice::from_raw_parts(p, len) }
}

// ---------------------------------------------------------------------------
// session callbacks
// ---------------------------------------------------------------------------

/// `php_openssl_get_ctx_stream_data_index`: the context's ex data is the
/// [`Shared`] of the stream that created it.
fn ctx_data_index() -> c_int {
    static IDX: OnceLock<c_int> = OnceLock::new();
    *IDX.get_or_init(|| {
        super::super::init();
        unsafe { sys::SSL_CTX_get_ex_new_index(0, ptr::null_mut(), None, None, None) }
    })
}

pub(super) fn set_ctx_stream(ctx: *mut sys::SSL_CTX, sh: &Shared) {
    unsafe { sys::SSL_CTX_set_ex_data(ctx, ctx_data_index(), sh as *const Shared as *mut c_void) };
}

/// Clear the context's stream if it is `sh`'s: the context may outlive it.
pub(super) fn clear_ctx_stream(ctx: *mut sys::SSL_CTX, sh: &Shared) {
    unsafe {
        if ptr::eq(sys::SSL_CTX_get_ex_data(ctx, ctx_data_index()).cast(), sh) {
            sys::SSL_CTX_set_ex_data(ctx, ctx_data_index(), ptr::null_mut());
        }
    }
}

/// `php_openssl_session_new_cb`.
unsafe extern "C" fn session_new_cb(ssl: *mut sys::SSL, session: *mut sys::SSL_SESSION) -> c_int {
    super::super::guard(0, || {
        let Some(sh) = shared_of(ssl) else { return 0 };
        let cbs = sh.callbacks.borrow().clone();
        let (Some(cb), Some(session)) = (&cbs.session_new, SessionRef::share(session)) else {
            return 0;
        };
        match op() {
            Op::Handshake if !ffi::aborted() => {
                if let Some(v) = ffi::call_host(|host| session::session_object(host, session)) {
                    call(&sh.stream, cb, Some(v));
                }
            }
            Op::Io(_) => sh.deferred.borrow_mut().push(Deferred::New(session)),
            _ => {}
        }
        0
    })
}

/// `php_openssl_session_get_cb`. (Only a renegotiation could ask during a
/// read, where no host is reachable: no session then, so the handshake is a
/// full one. rhp never allows a client to renegotiate.)
unsafe extern "C" fn session_get_cb(
    ssl: *mut sys::SSL,
    session_id: *const c_uchar,
    session_id_len: c_int,
    copy: *mut c_int,
) -> *mut sys::SSL_SESSION {
    unsafe { *copy = 0 };
    super::super::guard(ptr::null_mut(), || {
        let Some(sh) = shared_of(ssl) else {
            return ptr::null_mut();
        };
        let cbs = sh.callbacks.borrow().clone();
        let Some(cb) = &cbs.session_get else {
            return ptr::null_mut();
        };
        let id = Value::str(bytes(session_id, session_id_len.max(0) as usize));
        let Some(r) = call(&sh.stream, cb, Some(id)) else {
            return ptr::null_mut();
        };
        let r = rhp_values::ops::deref(&r);
        if ffi::call_host(|host| Ok(session::is_session(host, &r))) == Some(true) {
            // OpenSSL takes the new reference.
            return session::session_of(&r)
                .and_then(|s| SessionRef::share(s.ptr()))
                .map_or(ptr::null_mut(), SessionRef::release);
        }
        if !matches!(r, Value::Null) {
            let msg = "session_get_cb return type must be null or Openssl\\Session";
            stash_error("TypeError", msg.into());
        }
        ptr::null_mut()
    })
}

/// `php_openssl_session_remove_cb`.
unsafe extern "C" fn session_remove_cb(ctx: *mut sys::SSL_CTX, session: *mut sys::SSL_SESSION) {
    super::super::guard((), || {
        let sh = unsafe { sys::SSL_CTX_get_ex_data(ctx, ctx_data_index()) } as *const Shared;
        if sh.is_null() {
            return;
        }
        // SAFETY: cleared before the Shared is freed (`clear_ctx_stream`).
        let sh = unsafe { &*sh };
        let cbs = sh.callbacks.borrow().clone();
        let Some(cb) = &cbs.session_remove else {
            return;
        };
        let id = session::session_id(session);
        match op() {
            Op::Handshake => {
                call(&sh.stream, cb, Some(Value::str(id)));
            }
            Op::Io(io) => {
                // SAFETY: the state of the stream being read.
                let io = unsafe { &*io };
                io.deferred.borrow_mut().push(Deferred::Removed {
                    cb: cb.clone(),
                    stream: sh.stream.borrow().clone(),
                    id: id.to_vec(),
                });
            }
            Op::None => {}
        }
    })
}

/// Make the callbacks a read of the stream `res` could not
/// ([`Shared::deferred`]). `take` hands over the queue and the stream's
/// callbacks.
pub(super) fn run_deferred(
    host: &mut dyn Host,
    res: &Value,
    queue: Vec<Deferred>,
    cbs: &Callbacks,
) -> Result<(), Thrown> {
    for d in queue {
        // (php calls nothing while an exception is pending)
        if host.has_pending_throw() {
            break;
        }
        match d {
            Deferred::New(session) => {
                if let Some(cb) = &cbs.session_new {
                    let v = session::session_object(host, session)?;
                    invoke(host, res, cb, Some(v))?;
                }
            }
            Deferred::Removed { cb, stream, id } => {
                if let Some(r) = stream.upgrade() {
                    invoke(host, &Value::Resource(r), &cb, Some(Value::str(id)))?;
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// setup
// ---------------------------------------------------------------------------

/// What the `php_openssl_setup_*` functions work on. Their `Err(())` is
/// FAILURE, the exception (if any) with the host ([`raise`]).
pub(super) struct Setup<'a> {
    pub host: &'a mut dyn Host,
    pub t: &'a mut SslSock,
    pub opts: &'a Opts,
    pub persistent: bool,
}

type Done = Result<(), ()>;

impl Setup<'_> {
    /// `php_openssl_validate_and_allocate_*_callback`: the callback of
    /// option `name`, `None` when it is not set.
    fn callback(&mut self, name: &str) -> Result<Option<Value>, ()> {
        let Some(v) = self.opts.get(name) else {
            return Ok(None);
        };
        if self.persistent {
            warn(
                Code::PersistentNotSupported,
                format!("{name} is not supported for persistent streams"),
            );
            return Err(());
        }
        // zend_is_callable_check_class refuses any class while an earlier
        // option's exception is pending, and gives no reason if it exists.
        let refused = names_class(&v) && self.host.has_pending_throw();
        let t = match self.host.check_callable(&v) {
            Ok(why) if refused && !why.as_ref().is_some_and(|w| w.0.starts_with(b"class \"")) => {
                Thrown::type_error(format!("{name} must be a valid callback"))
            }
            Ok(None) => return Ok(Some(self.host.keep_callable(v))),
            Ok(Some(why)) => {
                let head = format!("{name} must be a valid callback, ");
                why.type_error(self.host, &head)
            }
            Err(t) => t,
        };
        raise(self.host, t);
        Err(())
    }

    fn set(&mut self, f: impl FnOnce(&mut Callbacks)) {
        f(Rc::make_mut(&mut self.t.shared.callbacks.borrow_mut()));
    }

    fn type_error(&mut self, msg: &'static str) -> Done {
        raise(self.host, Thrown::type_error(msg));
        Err(())
    }

    /// `php_openssl_setup_client_session`.
    pub fn client_session(&mut self) -> Done {
        let mut cache = false;
        if let Some(v) = self.opts.get("session_data") {
            if session::is_session(self.host, &v) {
                cache = true;
            } else if !matches!(v, Value::Null) {
                return self.type_error("session_data must be an Openssl\\Session instance");
            }
        }
        if let Some(cb) = self.callback("session_new_cb")? {
            self.set(|c| c.session_new = Some(cb));
            unsafe { sys::SSL_CTX_sess_set_new_cb(self.t.ctx, Some(session_new_cb)) };
            cache = true;
        }
        if cache {
            let mode = sys::SSL_SESS_CACHE_CLIENT | sys::SSL_SESS_CACHE_NO_INTERNAL;
            unsafe { sys::SSL_CTX_set_session_cache_mode(self.t.ctx, mode) };
        }
        Ok(())
    }

    /// `php_openssl_setup_server_session`.
    pub fn server_session(&mut self) -> Done {
        let ctx = self.t.ctx;
        let get = self.callback("session_get_cb")?;
        let has_get_cb = get.is_some();
        if get.is_some() {
            self.set(|c| c.session_get = get);
        }
        let mut has_id_context = false;
        if let Some(v) = self.opts.get("session_id_context") {
            let Value::Str(id) = v else {
                return self.type_error("session_id_context must be a non empty string");
            };
            if id.is_empty() {
                return self.type_error("session_id_context must be a non empty string");
            }
            set_session_id_context(ctx, id.as_bytes());
            has_id_context = true;
        }
        let verifies = unsafe { sys::SSL_CTX_get_verify_mode(ctx) } & sys::SSL_VERIFY_PEER != 0;
        let new = self.callback("session_new_cb")?;
        let has_new_cb = new.is_some();
        if new.is_some() {
            self.set(|c| c.session_new = new);
            if !has_id_context && verifies {
                let msg = "session_id_context must be set if session_new_cb is set";
                raise_value_error(self.host, msg);
                return Err(());
            }
        }
        if has_get_cb && !has_new_cb {
            let msg = "session_new_cb is required when session_get_cb is provided";
            raise_value_error(self.host, msg);
            return Err(());
        }
        let remove = self.callback("session_remove_cb")?;
        let has_remove_cb = remove.is_some();
        if remove.is_some() {
            self.set(|c| c.session_remove = remove);
        }
        if has_get_cb {
            // the sessions are PHP's: no cache of OpenSSL's, and no tickets
            unsafe {
                sys::SSL_CTX_set_session_cache_mode(
                    ctx,
                    sys::SSL_SESS_CACHE_SERVER | sys::SSL_SESS_CACHE_NO_INTERNAL,
                );
                sys::SSL_CTX_sess_set_new_cb(ctx, Some(session_new_cb));
                sys::SSL_CTX_sess_set_get_cb(ctx, Some(session_get_cb));
                if has_remove_cb {
                    sys::SSL_CTX_sess_set_remove_cb(ctx, Some(session_remove_cb));
                }
                sys::SSL_CTX_set_options(ctx, sys::SSL_OP_NO_TICKET);
            }
            if self.opts.is_true("no_ticket") == Some(false) {
                let msg = "Session tickets cannot be enabled when session_get_cb is set";
                raise_value_error(self.host, msg);
            }
        } else if self.opts.is_true("session_cache") == Some(true) {
            if !has_id_context && verifies {
                let msg = "session_id_context must be set for internal session cache";
                raise_value_error(self.host, msg);
            }
            unsafe { sys::SSL_CTX_set_session_cache_mode(ctx, sys::SSL_SESS_CACHE_SERVER) };
            match self.opts.long(self.host, "session_cache_size") {
                None => {
                    unsafe { sys::SSL_CTX_sess_set_cache_size(ctx, 20480) };
                }
                Some(n) if n > 0 => {
                    unsafe { sys::SSL_CTX_sess_set_cache_size(ctx, n as c_long) };
                }
                Some(_) => {
                    raise_value_error(self.host, "session_cache_size must be positive");
                }
            }
            match self.opts.long(self.host, "session_timeout") {
                None => {
                    unsafe { sys::SSL_CTX_set_timeout(ctx, 300) };
                }
                Some(n) if n > 0 => {
                    unsafe { sys::SSL_CTX_set_timeout(ctx, n as c_long) };
                }
                Some(_) => raise_value_error(self.host, "session_timeout must be positive"),
            }
            if has_new_cb {
                unsafe { sys::SSL_CTX_sess_set_new_cb(ctx, Some(session_new_cb)) };
            }
        } else {
            unsafe { sys::SSL_CTX_set_session_cache_mode(ctx, sys::SSL_SESS_CACHE_OFF) };
        }
        Ok(())
    }

    /// `php_openssl_setup_client_psk`.
    pub fn client_psk(&mut self) -> Done {
        let Some(cb) = self.callback("psk_client_cb")? else {
            return Ok(());
        };
        self.set(|c| c.psk_client = Some(cb));
        unsafe {
            // php leaves the TLS 1.2 half out under OPENSSL_NO_PSK; so does
            // openssl-sys, and no OpenSSL rhp supports is built that way.
            sys::SSL_CTX_set_psk_client_callback(self.t.ctx, Some(psk_client_cb));
            sys::SSL_CTX_set_psk_use_session_callback(self.t.ctx, Some(psk_use_session_cb));
        }
        Ok(())
    }

    /// `php_openssl_setup_server_psk`.
    pub fn server_psk(&mut self) -> Done {
        let Some(cb) = self.callback("psk_server_cb")? else {
            return Ok(());
        };
        self.set(|c| c.psk_server = Some(cb));
        unsafe {
            sys::SSL_CTX_set_psk_server_callback(self.t.ctx, Some(psk_server_cb));
            sys::SSL_CTX_set_psk_find_session_callback(self.t.ctx, Some(psk_find_session_cb));
        }
        if self.opts.get("session_id_context").is_none() {
            set_session_id_context(self.t.ctx, b"PHP_PSK");
        }
        Ok(())
    }

    /// `php_openssl_setup_client_early_data`: what to send as early data.
    pub fn client_early_data(&mut self) -> Done {
        let Some(v) = self.opts.get("early_data") else {
            return Ok(());
        };
        let Value::Str(data) = v else {
            return self.type_error("early_data must be a string");
        };
        if !data.is_empty() {
            self.t.early_send = Some(data.as_bytes().to_vec());
        }
        Ok(())
    }

    /// `php_openssl_setup_server_early_data`.
    pub fn server_early_data(&mut self) -> Done {
        let mut max = self.opts.long(self.host, "max_early_data").unwrap_or(0);
        if !(0..=u32::MAX as i64).contains(&max) {
            let msg = format!("max_early_data must be between 0 and {}", u32::MAX);
            raise_value_error(self.host, &msg);
            return Err(());
        }
        if let Some(cb) = self.callback("early_data_cb")? {
            self.set(|c| c.early_data = Some(cb));
            // a callback alone turns 0-RTT on
            if max == 0 {
                max = EARLY_DATA_CHUNK as i64;
            }
        }
        if max > 0 {
            let ctx = self.t.ctx;
            unsafe {
                sys::SSL_CTX_set_max_early_data(ctx, max as u32);
                sys::SSL_CTX_set_recv_max_early_data(ctx, max as u32);
                // 0-RTT needs a resumed session
                let mode =
                    sys::SSL_CTX_ctrl(ctx, sys::SSL_CTRL_GET_SESS_CACHE_MODE, 0, ptr::null_mut());
                if mode == sys::SSL_SESS_CACHE_OFF {
                    sys::SSL_CTX_set_session_cache_mode(ctx, sys::SSL_SESS_CACHE_SERVER);
                }
            }
        }
        Ok(())
    }
}

/// Whether the callable names its class: `'A::b'` or `['A', 'b']`.
fn names_class(v: &Value) -> bool {
    match v {
        Value::Str(s) => s.as_bytes().windows(2).skip(1).any(|w| w == b"::"),
        Value::Array(a) => {
            let class = a.get(&ArrayKey::Int(0)).map(rhp_values::ops::deref);
            matches!(class, Some(Value::Str(_)))
        }
        _ => false,
    }
}

fn set_session_id_context(ctx: *mut sys::SSL_CTX, id: &[u8]) {
    unsafe { sys::SSL_CTX_set_session_id_context(ctx, id.as_ptr(), id.len() as c_uint) };
}

/// Whether a listener creates its context at once, to share it for session
/// resumption and early data (`php_openssl_is_session_cache_enabled`,
/// `php_openssl_is_server_early_data_enabled`).
pub(super) fn wants_shared_ctx(host: &mut dyn Host, opts: &Opts) -> bool {
    let cache = match opts.is_true("session_cache") {
        Some(on) => on,
        None => opts.get("session_get_cb").is_some(),
    };
    cache
        || (super::have_tls13()
            && (opts.get("early_data_cb").is_some()
                || opts.long(host, "max_early_data").is_some_and(|n| n > 0)))
}

/// `php_openssl_apply_client_session_data`.
pub(super) fn apply_client_session_data(host: &mut dyn Host, t: &SslSock, opts: &Opts) -> Done {
    let v = match opts.get("session_data") {
        None | Some(Value::Null) => return Ok(()),
        Some(v) => v,
    };
    if !session::is_session(host, &v) {
        let msg = "session_data must be an Openssl\\Session instance";
        raise(host, Thrown::type_error(msg));
        return Err(());
    }
    let Some(session) = session::session_of(&v) else {
        warn(
            Code::Generic,
            "Invalid Openssl\\Session object, falling back to full handshake",
        );
        return Err(());
    };
    if unsafe { sys::SSL_set_session(t.ssl, session.ptr()) } != 1 {
        warn(
            Code::ResumptionFailed,
            "Failed to set session for resumption, falling back to full handshake",
        );
        unsafe { sys::ERR_clear_error() };
        return Err(());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// the handshake
// ---------------------------------------------------------------------------

/// Whether the handshake starts with early data: a client that has some and
/// resumes a session that allows it, a server that accepts it.
pub(super) fn start_early_data(t: &mut SslSock) {
    if !super::have_tls13() {
        return;
    }
    let active = unsafe {
        if t.is_client {
            let sess = sys::SSL_get_session(t.ssl);
            t.early_send.is_some()
                && !sess.is_null()
                && sys::SSL_SESSION_get_max_early_data(sess) > 0
        } else {
            sys::SSL_get_max_early_data(t.ssl) > 0
        }
    };
    if active {
        t.early_state = EarlyState::Active;
    }
}

/// `php_openssl_do_handshake`: one step, early data first.
pub(super) fn do_handshake(t: &mut SslSock) -> c_int {
    if t.is_client {
        // php_openssl_handshake_client_early_data
        while t.early_state == EarlyState::Active {
            let data = t.early_send.as_deref().unwrap_or_default();
            let left = &data[t.early_offset..];
            let mut written = 0;
            let ret = unsafe {
                sys::SSL_write_early_data(t.ssl, left.as_ptr().cast(), left.len(), &mut written)
            };
            if ret <= 0 {
                return ret;
            }
            t.early_offset += written;
            if t.early_offset >= data.len() {
                t.early_state = EarlyState::Done;
            }
        }
        return unsafe { sys::SSL_connect(t.ssl) };
    }
    // php_openssl_handshake_server_early_data
    if t.early_state == EarlyState::Active {
        let mut buf = vec![0u8; EARLY_DATA_CHUNK];
        loop {
            let mut n = 0;
            let ret = unsafe {
                sys::SSL_read_early_data(t.ssl, buf.as_mut_ptr().cast(), buf.len(), &mut n)
            };
            match ret {
                // the caller asks SSL_get_error()
                sys::SSL_READ_EARLY_DATA_ERROR => return 0,
                sys::SSL_READ_EARLY_DATA_SUCCESS => {
                    let cbs = t.shared.callbacks.borrow().clone();
                    if let Some(cb) = cbs.early_data.as_ref().filter(|_| n > 0) {
                        call(&t.shared.stream, cb, Some(Value::str(&buf[..n])));
                    }
                }
                _ => break,
            }
        }
        t.early_state = EarlyState::Done;
    }
    unsafe { sys::SSL_accept(t.ssl) }
}

/// The `early_data` of the meta data: only when it was attempted.
pub(super) fn early_data_status(t: &SslSock) -> Option<&'static str> {
    (t.early_state == EarlyState::Done).then(|| {
        match unsafe { sys::SSL_get_early_data_status(t.ssl) } {
            sys::SSL_EARLY_DATA_ACCEPTED => "accepted",
            sys::SSL_EARLY_DATA_REJECTED => "rejected",
            _ => "not_sent",
        }
    })
}
