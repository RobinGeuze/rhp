//! The FTP client of php-src ext/ftp/ftp.c: the control and data
//! connections on raw sockets, with TLS straight on OpenSSL as php does it
//! (not through the stream transports).
//!
//! C goes on when a warning's handler has thrown, with the exception
//! pending; so does this port: [`Op`] keeps the first one until the builtin
//! returns ([`Op::finish`]).

use std::cell::{Cell, RefCell};
use std::ffi::{c_int, c_long, c_ulong, c_void};
use std::os::fd::RawFd;
use std::ptr;
use std::rc::Rc;
use std::time::Instant;

use rhp_values::{ArrayKey, PhpArray, PhpStr, Value};

use crate::ext::openssl::sys as ssl;
use crate::main::network::{connect_socket, getaddresses, Addr};
use crate::main::streams::{errno, strerror};
use crate::{Host, Thrown};

pub(super) const PHP_FTP_FAILED: i64 = 0;
pub(super) const PHP_FTP_FINISHED: i64 = 1;
pub(super) const PHP_FTP_MOREDATA: i64 = 2;

pub(super) const FTPTYPE_ASCII: i64 = 1;
pub(super) const FTPTYPE_IMAGE: i64 = 2;

const FTP_BUFSIZE: usize = 4096;

const POLLREADABLE: i16 = libc::POLLIN | libc::POLLERR | libc::POLLHUP;
const POLLIN_PRI: i16 = libc::POLLIN | libc::POLLPRI;

#[allow(non_snake_case)]
extern "C" {
    fn SSL_get1_session(ssl: *mut ssl::SSL) -> *mut ssl::SSL_SESSION;
}

/// databuf_t
struct Data {
    /// listener socket
    listener: Cell<RawFd>,
    /// data connection
    fd: Cell<RawFd>,
    ssl_handle: Cell<*mut ssl::SSL>,
    ssl_active: Cell<bool>,
}

/// ftpbuf_t
pub(super) struct Ftp {
    /// control connection
    fd: RawFd,
    /// local address
    localaddr: Addr,
    /// last response code
    resp: Cell<i32>,
    /// last response text
    inbuf: RefCell<Box<[u8; FTP_BUFSIZE]>>,
    /// offset and number of the characters read past the last line
    extra: Cell<Option<(usize, usize)>>,
    /// cached pwd
    pwd: RefCell<Option<Vec<u8>>>,
    /// cached system type
    syst: RefCell<Option<Vec<u8>>>,
    /// current transfer type (0: none set yet)
    type_: Cell<i64>,
    /// 0=off; 1=pasv; 2=ready
    pasv: Cell<u8>,
    /// passive mode address
    pasvaddr: Cell<Option<(libc::sockaddr_storage, libc::socklen_t)>>,
    pub(super) timeout_sec: Cell<i64>,
    pub(super) autoseek: Cell<bool>,
    pub(super) usepasvaddress: Cell<bool>,

    /// Data connection for "nonblocking" transfers
    data: RefCell<Option<Rc<Data>>>,
    /// output stream for "nonblocking" transfers
    pub(super) stream: RefCell<Option<Value>>,
    /// "nonblocking" transfer in progress
    pub(super) nb: Cell<bool>,
    /// engine transfer in progress; blocks re-entrant ftp_close
    pub(super) in_use: Cell<bool>,
    /// last char of previous call
    lastch: Cell<u8>,
    /// recv = 0 / send = 1
    pub(super) direction: Cell<bool>,
    pub(super) closestream: Cell<bool>,

    /// enable(1) or disable(0) ssl
    use_ssl: bool,
    /// en/disable ssl for the dataconnection
    use_ssl_for_data: Cell<bool>,
    /// old mode = forced data encryption
    old_ssl: Cell<bool>,
    /// ssl active on control conn
    ssl_active: Cell<bool>,
    ssl_handle: Cell<*mut ssl::SSL>,
    /// last negotiated session. Boxed: OpenSSL's callback holds its address.
    last_ssl_session: Box<Cell<*mut ssl::SSL_SESSION>>,
}

/// closesocket()
fn closesocket(fd: RawFd) {
    unsafe { libc::close(fd) };
}

/// php_pollfd_for_ms
fn pollfd_for_ms(fd: RawFd, events: i16, ms: c_int) -> c_int {
    let mut p = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    let n = unsafe { libc::poll(&mut p, 1, ms) };
    if n > 0 {
        p.revents as c_int
    } else {
        n
    }
}

/// my_poll: the errno of a failure, and of a timeout ETIMEDOUT.
fn my_poll(fd: RawFd, events: i16, timeout_ms: i64) -> Result<(), c_int> {
    let mut timeout_ns = timeout_ms as i128 * 1_000_000;
    loop {
        let start = Instant::now();
        let ms = (timeout_ns / 1_000_000).min(c_int::MAX as i128) as c_int;
        match pollfd_for_ms(fd, events, ms) {
            0 => return Err(libc::ETIMEDOUT),
            -1 if errno() == libc::EINTR => {
                let delta = start.elapsed().as_nanos() as i128;
                if delta > timeout_ns {
                    return Err(libc::ETIMEDOUT);
                }
                timeout_ns -= delta;
            }
            n if n < 0 => return Err(errno()),
            _ => return Ok(()),
        }
    }
}

unsafe extern "C" fn ftp_ssl_new_session_cb(s: *mut ssl::SSL, _: *mut ssl::SSL_SESSION) -> c_int {
    // Technically there can be multiple sessions per connection, but we only
    // care about the most recent one.
    unsafe {
        let last = ssl::SSL_get_ex_data(s, 0) as *const Cell<*mut ssl::SSL_SESSION>;
        if let Some(last) = last.as_ref() {
            let old = last.replace(SSL_get1_session(s));
            if !old.is_null() {
                ssl::SSL_SESSION_free(old);
            }
        }
    }
    // Return 0 as we are not using OpenSSL's session cache.
    0
}

/// ftp_ssl_shutdown: the warnings it gives.
fn ftp_ssl_shutdown(fd: RawFd, handle: *mut ssl::SSL) -> Vec<String> {
    // In TLS 1.3 it's common to receive session tickets after the handshake
    // has completed. We need to train the socket (read the tickets until
    // EOF/close_notify alert) before closing the socket. Otherwise the server
    // might get an ECONNRESET which might lead to data truncation on server
    // side.
    let mut warnings = Vec::new();
    let mut buf = [0u8; 256];
    unsafe {
        let r = ssl::SSL_shutdown(handle);
        if r < 0 {
            warnings.push("SSL_shutdown failed".to_string());
        }
        // The shutdown is not yet finished. Call SSL_read() to do a
        // bidirectional shutdown. Don't report timeouts on the control
        // channel if we're negotiating a shutdown already. Some servers
        // don't put a final response.
        let mut done = r != 0;
        while !done {
            match my_poll(fd, POLLREADABLE, 1000) {
                Ok(()) => {}
                Err(libc::ETIMEDOUT) => break,
                Err(e) => {
                    warnings.push(strerror(e));
                    break;
                }
            }
            ssl::ERR_clear_error();
            let nread = ssl::SSL_read(handle, buf.as_mut_ptr().cast(), buf.len() as c_int);
            if nread > 0 {
                continue;
            }
            match ssl::SSL_get_error(handle, nread) {
                // there's data pending, re-invoke SSL_read()
                ssl::SSL_ERROR_WANT_READ => {}
                // The expected response; or SSL wants a write (really odd);
                // or most likely the peer closed the connection without
                // sending a close_notify shutdown alert: bail out to avoid
                // raising a spurious warning.
                ssl::SSL_ERROR_NONE
                | ssl::SSL_ERROR_ZERO_RETURN
                | ssl::SSL_ERROR_WANT_WRITE
                | ssl::SSL_ERROR_SYSCALL => done = true,
                _ => {
                    let e = ssl::ERR_get_error();
                    if e != 0 {
                        ssl::ERR_error_string_n(e, buf.as_mut_ptr().cast(), buf.len());
                        warnings.push(format!(
                            "SSL_read on shutdown: {}",
                            String::from_utf8_lossy(c_text(&buf))
                        ));
                    } else if errno() != 0 {
                        warnings.push(format!(
                            "SSL_read on shutdown: {} ({})",
                            strerror(errno()),
                            errno()
                        ));
                    }
                    done = true;
                }
            }
        }
        ssl::SSL_free(handle);
    }
    warnings
}

/// The key zend_hash_str_update() makes: a string, digits or not.
fn key(s: &[u8]) -> ArrayKey {
    ArrayKey::Str(PhpStr::from_bytes(s))
}

/// The bytes before the first NUL.
fn c_text(s: &[u8]) -> &[u8] {
    &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]
}

impl Ftp {
    /// data_close: the warnings of its TLS shutdown.
    fn data_close(&self) -> Vec<String> {
        let Some(data) = self.data.take() else {
            return Vec::new();
        };
        let mut warnings = Vec::new();
        for fd in [&data.listener, &data.fd] {
            let fd = fd.replace(-1);
            if fd == -1 {
                continue;
            }
            if data.ssl_active.replace(false) {
                // don't free the data context, it's the same as the control
                let handle = data.ssl_handle.replace(ptr::null_mut());
                warnings.extend(ftp_ssl_shutdown(fd, handle));
            }
            closesocket(fd);
        }
        warnings
    }

    /// `ftp->inbuf` as the C string it is.
    pub(super) fn inbuf(&self) -> Vec<u8> {
        c_text(&self.inbuf.borrow()[..]).to_vec()
    }
}

impl Drop for Ftp {
    /// ftp_close: what is left of it once the stream is closed ([`Op::close`]
    /// reports the warnings when there is a script to report to).
    fn drop(&mut self) {
        self.data_close();
        if self.ssl_active.get() {
            ftp_ssl_shutdown(self.fd, self.ssl_handle.get());
        }
        closesocket(self.fd);
        let session = self.last_ssl_session.get();
        if !session.is_null() {
            unsafe { ssl::SSL_SESSION_free(session) };
        }
    }
}

/// php_network_connect_socket_to_host(host, port, SOCK_STREAM, 0, &tv)
fn connect(
    host: &mut dyn Host,
    fname: &str,
    name: &[u8],
    port: u16,
    timeout_sec: i64,
) -> Result<Option<RawFd>, Thrown> {
    let addrs = match getaddresses(host, fname, name, libc::SOCK_STREAM) {
        Ok(a) => a,
        Err((_, warned)) => return warned.map(|()| None),
    };
    let limit = crate::main::network::deadline((timeout_sec, 0));
    let mut working = (timeout_sec, 0);
    for mut a in addrs {
        let family = a.family();
        if family != libc::AF_INET && family != libc::AF_INET6 {
            continue;
        }
        a.set_port(port);
        let fd = unsafe { libc::socket(family, libc::SOCK_STREAM, 0) };
        if fd < 0 {
            continue;
        }
        if connect_socket(fd, &a, false, Some(working)).is_ok() {
            return Ok(Some(fd));
        }
        closesocket(fd);
        if let Some(l) = limit {
            let left = l.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            working = (left.as_secs() as i64, left.subsec_micros() as i64);
        }
    }
    Ok(None)
}

/// getsockname()/getpeername()
fn sock_addr(fd: RawFd, peer: bool) -> Result<Addr, i32> {
    unsafe {
        let mut storage: libc::sockaddr_storage = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
        let p = &mut storage as *mut _ as *mut libc::sockaddr;
        let r = if peer {
            libc::getpeername(fd, p, &mut len)
        } else {
            libc::getsockname(fd, p, &mut len)
        };
        if r != 0 {
            return Err(errno());
        }
        Ok(Addr { storage, len })
    }
}

/// One call into the client: the connection, the builtin's name for its
/// messages, and the first exception their handlers threw.
pub(super) struct Op<'a> {
    pub(super) host: &'a mut dyn Host,
    pub(super) fname: &'a str,
    pub(super) ftp: Rc<Ftp>,
    thrown: Option<Thrown>,
}

/// ftp_open
pub(super) fn open(
    host: &mut dyn Host,
    fname: &str,
    name: &[u8],
    port: i64,
    timeout_sec: i64,
    use_ssl: bool,
) -> Result<Option<Rc<Ftp>>, Thrown> {
    let port = if port as u16 != 0 { port as u16 } else { 21 };
    let Some(fd) = connect(host, fname, name, port, timeout_sec)? else {
        return Ok(None);
    };
    let localaddr = match sock_addr(fd, false) {
        Ok(a) => a,
        Err(e) => {
            closesocket(fd);
            crate::warn(
                host,
                fname,
                &format!("getsockname failed: {} ({e})", strerror(e)),
            )?;
            return Ok(None);
        }
    };
    let ftp = Rc::new(Ftp {
        fd,
        localaddr,
        resp: Cell::new(0),
        inbuf: RefCell::new(Box::new([0; FTP_BUFSIZE])),
        extra: Cell::new(None),
        pwd: RefCell::default(),
        syst: RefCell::default(),
        type_: Cell::new(0),
        pasv: Cell::new(0),
        pasvaddr: Cell::new(None),
        timeout_sec: Cell::new(timeout_sec),
        autoseek: Cell::new(true),
        usepasvaddress: Cell::new(true),
        data: RefCell::default(),
        stream: RefCell::default(),
        nb: Cell::new(false),
        in_use: Cell::new(false),
        lastch: Cell::new(0),
        direction: Cell::new(false),
        closestream: Cell::new(false),
        use_ssl,
        use_ssl_for_data: Cell::new(false),
        old_ssl: Cell::new(false),
        ssl_active: Cell::new(false),
        ssl_handle: Cell::new(ptr::null_mut()),
        last_ssl_session: Box::new(Cell::new(ptr::null_mut())),
    });
    let mut op = Op::new(host, fname, ftp);
    let ok = op.getresp() && op.ftp.resp.get() == 220;
    let ftp = op.ftp.clone();
    op.finish(ok.then_some(ftp))
}

impl<'a> Op<'a> {
    pub(super) fn new(host: &'a mut dyn Host, fname: &'a str, ftp: Rc<Ftp>) -> Op<'a> {
        Op {
            host,
            fname,
            ftp,
            thrown: None,
        }
    }

    /// The builtin's return value, or the exception a handler threw.
    pub(super) fn finish<T>(self, v: T) -> Result<T, Thrown> {
        match self.thrown {
            Some(t) => Err(t),
            None => Ok(v),
        }
    }

    pub(super) fn keep<T: Default>(&mut self, r: Result<T, Thrown>) -> T {
        r.unwrap_or_else(|t| {
            self.thrown.get_or_insert(t);
            T::default()
        })
    }

    pub(super) fn warn(&mut self, msg: impl AsRef<[u8]>) {
        let r = if self.fname.is_empty() {
            // (the connection is freed: named after what runs)
            self.host.docref_diagnostic(crate::E_WARNING, msg.as_ref())
        } else {
            crate::warn(self.host, self.fname, msg.as_ref())
        };
        self.keep(r)
    }

    /// The warning with the server's text, when there is any.
    pub(super) fn warn_inbuf(&mut self) {
        let text = self.ftp.inbuf();
        if !text.is_empty() {
            self.warn(text);
        }
    }

    fn warn_all(&mut self, warnings: Vec<String>) {
        for w in warnings {
            self.warn(w);
        }
    }

    fn in_use_warning(&mut self) {
        self.warn("FTP\\Connection is already in use");
    }

    fn data_close(&mut self) {
        let w = self.ftp.data_close();
        self.warn_all(w);
    }

    /// ftp_close, but for the sockets [`Ftp`]'s drop closes.
    pub(super) fn close(&mut self) {
        self.data_close();
        let stream = self.ftp.stream.take();
        if let Some(s) = stream.filter(|_| self.ftp.closestream.get()) {
            self.host.stream_close(&s);
        }
        if self.ftp.ssl_active.replace(false) {
            let handle = self.ftp.ssl_handle.replace(ptr::null_mut());
            let w = ftp_ssl_shutdown(self.ftp.fd, handle);
            self.warn_all(w);
        }
    }

    // ---- commands ----

    /// ftp_putcmd
    fn putcmd(&mut self, cmd: &[u8], args: Option<&[u8]>) -> bool {
        let has_eol = |s: &[u8]| c_text(s).iter().any(|b| matches!(b, b'\r' | b'\n'));
        if has_eol(cmd) {
            return false;
        }
        // build the output buffer
        let mut data = c_text(cmd).to_vec();
        match args {
            Some(args) if !c_text(args).is_empty() => {
                if cmd.len() + args.len() + 4 > FTP_BUFSIZE || has_eol(args) {
                    return false;
                }
                data.push(b' ');
                data.extend_from_slice(c_text(args));
            }
            _ if cmd.len() + 3 > FTP_BUFSIZE => return false,
            _ => {}
        }
        data.extend_from_slice(b"\r\n");

        // Clear the inbuf and extra-lines buffer
        self.ftp.inbuf.borrow_mut()[0] = 0;
        self.ftp.extra.set(None);
        self.send(None, &data)
    }

    /// A command and its response; false when either fails.
    fn command(&mut self, cmd: &[u8], args: Option<&[u8]>) -> bool {
        self.putcmd(cmd, args) && self.getresp()
    }

    /// [`Op::command`], with one of `ok` as the response code.
    fn expect(&mut self, cmd: &[u8], args: Option<&[u8]>, ok: &[i32]) -> bool {
        self.command(cmd, args) && ok.contains(&self.ftp.resp.get())
    }

    /// `ftp_getresp(ftp)` with one of `ok` as the code.
    fn response(&mut self, ok: &[i32]) -> bool {
        self.getresp() && ok.contains(&self.ftp.resp.get())
    }

    /// ftp_readline
    fn readline(&mut self) -> bool {
        let ftp = self.ftp.clone();
        // shift the extra to the front
        let mut size = FTP_BUFSIZE;
        let mut rcvd = 0;
        if let Some((at, len)) = ftp.extra.get() {
            ftp.inbuf.borrow_mut().copy_within(at..at + len, 0);
            rcvd = len;
        }
        let mut data = 0;
        loop {
            size -= rcvd;
            {
                let mut buf = ftp.inbuf.borrow_mut();
                let read = &buf[data..data + rcvd];
                if let Some(i) = read.iter().position(|b| matches!(b, b'\r' | b'\n')) {
                    let eol = data + i;
                    let mut next = eol + 1;
                    let end = data + rcvd;
                    if buf[eol] == b'\r' && next < end && buf[next] == b'\n' {
                        next += 1;
                    }
                    buf[eol] = 0;
                    ftp.extra.set((next < end).then_some((next, end - next)));
                    return true;
                }
                data += rcvd;
            }
            let mut n = -1;
            if size >= 2 {
                let mut chunk = vec![0u8; size - 1];
                n = self.recv(None, &mut chunk);
                if n >= 1 {
                    rcvd = n as usize;
                    ftp.inbuf.borrow_mut()[data..data + rcvd].copy_from_slice(&chunk[..rcvd]);
                }
            }
            if n < 1 {
                ftp.inbuf.borrow_mut()[data.min(FTP_BUFSIZE - 1)] = 0;
                return false;
            }
        }
    }

    /// The code of a response's last line.
    fn end_tag(&self) -> Option<i32> {
        let buf = self.ftp.inbuf.borrow();
        (buf[..3].iter().all(u8::is_ascii_digit) && buf[3] == b' ')
            .then(|| buf[..3].iter().fold(0, |n, b| n * 10 + (b - b'0') as i32))
    }

    /// ftp_getresp
    fn getresp(&mut self) -> bool {
        self.ftp.resp.set(0);
        let code = loop {
            if !self.readline() {
                return false;
            }
            // Break out when the end-tag is found
            if let Some(code) = self.end_tag() {
                break code;
            }
        };
        self.ftp.resp.set(code);
        self.ftp.inbuf.borrow_mut().copy_within(4.., 0);
        if let Some((at, len)) = self.ftp.extra.get() {
            self.ftp.extra.set(Some((at - 4, len)));
        }
        true
    }

    /// ftp_quit
    pub(super) fn quit(&mut self) -> bool {
        if !self.expect(b"QUIT", None, &[221]) {
            return false;
        }
        self.ftp.pwd.take();
        true
    }

    /// The TLS part of ftp_login: AUTH, the handshake, PBSZ and PROT.
    fn login_ssl(&mut self) -> bool {
        let ftp = self.ftp.clone();
        if !self.command(b"AUTH", Some(b"TLS")) {
            return false;
        }
        if ftp.resp.get() != 234 {
            if !self.command(b"AUTH", Some(b"SSL")) || ftp.resp.get() != 334 {
                return false;
            }
            ftp.old_ssl.set(true);
            ftp.use_ssl_for_data.set(true);
        }
        let handle = unsafe {
            let ctx = ssl::SSL_CTX_new(ssl::TLS_client_method());
            if ctx.is_null() {
                self.warn("Failed to create the SSL context");
                return false;
            }
            ssl::SSL_CTX_set_options(
                ctx,
                ssl::SSL_OP_ALL & !ssl::SSL_OP_DONT_INSERT_EMPTY_FRAGMENTS,
            );
            // Allow SSL to re-use sessions. We're relying on our own session
            // storage as only at most one session will ever be active per FTP
            // connection.
            ssl::SSL_CTX_set_session_cache_mode(
                ctx,
                (ssl::SSL_SESS_CACHE_BOTH | ssl::SSL_SESS_CACHE_NO_INTERNAL) as c_long,
            );
            ssl::SSL_CTX_sess_set_new_cb(ctx, Some(ftp_ssl_new_session_cb));
            let handle = ssl::SSL_new(ctx);
            ssl::SSL_CTX_free(ctx);
            handle
        };
        if handle.is_null() {
            self.warn("Failed to create the SSL handle");
            return false;
        }
        unsafe {
            self.set_app_data(handle);
            ssl::SSL_set_fd(handle, ftp.fd);
        }
        if !self.handshake(handle, ftp.fd, "SSL/TLS handshake failed") {
            return false;
        }
        ftp.ssl_handle.set(handle);
        ftp.ssl_active.set(true);

        if !ftp.old_ssl.get() {
            // set protection buffersize to zero, enable data conn encryption
            if !self.command(b"PBSZ", Some(b"0")) || !self.command(b"PROT", Some(b"P")) {
                return false;
            }
            ftp.use_ssl_for_data
                .set((200..=299).contains(&ftp.resp.get()));
        }
        true
    }

    /// `SSL_set_app_data(handle, ftp)`: needed for ftp_ssl_new_session_cb.
    unsafe fn set_app_data(&self, handle: *mut ssl::SSL) {
        let last: *const Cell<*mut ssl::SSL_SESSION> = &*self.ftp.last_ssl_session;
        unsafe { ssl::SSL_set_ex_data(handle, 0, last as *mut c_void) };
    }

    /// SSL_connect in a loop; frees `handle` when it fails.
    fn handshake(&mut self, handle: *mut ssl::SSL, fd: RawFd, failed: &str) -> bool {
        loop {
            let retry = unsafe {
                let res = ssl::SSL_connect(handle);
                match ssl::SSL_get_error(handle, res) {
                    ssl::SSL_ERROR_NONE => false,
                    ssl::SSL_ERROR_ZERO_RETURN => {
                        ssl::SSL_shutdown(handle);
                        false
                    }
                    ssl::SSL_ERROR_WANT_READ => pollfd_for_ms(fd, POLLIN_PRI, 300) > 0,
                    ssl::SSL_ERROR_WANT_WRITE => pollfd_for_ms(fd, libc::POLLOUT, 300) > 0,
                    _ => {
                        self.warn(failed);
                        ssl::SSL_shutdown(handle);
                        ssl::SSL_free(handle);
                        return false;
                    }
                }
            };
            if !retry {
                return true;
            }
        }
    }

    /// ftp_login
    pub(super) fn login(&mut self, user: &[u8], pass: &[u8]) -> bool {
        if self.ftp.use_ssl && !self.ftp.ssl_active.get() && !self.login_ssl() {
            return false;
        }
        if !self.command(b"USER", Some(user)) {
            return false;
        }
        match self.ftp.resp.get() {
            230 => true,
            331 => self.expect(b"PASS", Some(pass), &[230]),
            _ => false,
        }
    }

    /// ftp_syst
    pub(super) fn syst(&mut self) -> Option<Vec<u8>> {
        // default to cached value
        if let Some(s) = &*self.ftp.syst.borrow() {
            return Some(s.clone());
        }
        if !self.expect(b"SYST", None, &[215]) {
            return None;
        }
        let text = self.ftp.inbuf();
        let start = text.iter().position(|&b| b != b' ').unwrap_or(text.len());
        let syst = &text[start..];
        let end = syst.iter().position(|&b| b == b' ').unwrap_or(syst.len());
        *self.ftp.syst.borrow_mut() = Some(syst[..end].to_vec());
        Some(syst[..end].to_vec())
    }

    /// The text between the first and the last quote of the response:
    /// `Err` without a first one, `Ok(None)` without a second.
    fn quoted(&self) -> Result<Option<Vec<u8>>, ()> {
        let text = self.ftp.inbuf();
        let start = text.iter().position(|&b| b == b'"').ok_or(())? + 1;
        let end = text[start..].iter().rposition(|&b| b == b'"');
        Ok(end.map(|e| text[start..start + e].to_vec()))
    }

    /// ftp_pwd
    pub(super) fn pwd(&mut self) -> Option<Vec<u8>> {
        // default to cached value
        if let Some(s) = &*self.ftp.pwd.borrow() {
            return Some(s.clone());
        }
        if !self.expect(b"PWD", None, &[257]) {
            return None;
        }
        // copy out the pwd from response
        let pwd = self.quoted().ok()??;
        *self.ftp.pwd.borrow_mut() = Some(pwd.clone());
        Some(pwd)
    }

    /// ftp_exec
    pub(super) fn exec(&mut self, cmd: &[u8]) -> bool {
        self.expect(b"SITE EXEC", Some(cmd), &[200])
    }

    /// ftp_raw
    pub(super) fn raw(&mut self, cmd: &[u8]) -> Value {
        if !self.putcmd(cmd, None) {
            return Value::Null;
        }
        let mut lines = PhpArray::new();
        while self.readline() {
            lines.push(Value::str(self.ftp.inbuf()));
            if self.end_tag().is_some() {
                break;
            }
        }
        Value::Array(lines)
    }

    /// ftp_chdir
    pub(super) fn chdir(&mut self, dir: &[u8]) -> bool {
        self.ftp.pwd.take();
        self.expect(b"CWD", Some(dir), &[250])
    }

    /// ftp_cdup
    pub(super) fn cdup(&mut self) -> bool {
        self.ftp.pwd.take();
        self.expect(b"CDUP", None, &[250])
    }

    /// ftp_mkdir
    pub(super) fn mkdir(&mut self, dir: &[u8]) -> Option<Vec<u8>> {
        if !self.expect(b"MKD", Some(dir), &[257]) {
            return None;
        }
        // copy out the dir from response
        self.quoted().unwrap_or_else(|()| Some(dir.to_vec()))
    }

    /// ftp_rmdir
    pub(super) fn rmdir(&mut self, dir: &[u8]) -> bool {
        self.expect(b"RMD", Some(dir), &[250])
    }

    /// ftp_chmod
    pub(super) fn chmod(&mut self, mode: i32, filename: &[u8]) -> bool {
        if filename.is_empty() {
            return false;
        }
        let args = [format!("CHMOD {mode:o} ").as_bytes(), filename].concat();
        self.expect(b"SITE", Some(&args), &[200])
    }

    /// ftp_alloc: whether it succeeded, and the response.
    pub(super) fn alloc(&mut self, size: i64) -> (bool, Option<Vec<u8>>) {
        if size <= 0 || !self.command(b"ALLO", Some(size.to_string().as_bytes())) {
            return (false, None);
        }
        let ok = (200..300).contains(&self.ftp.resp.get());
        (ok, Some(self.ftp.inbuf()))
    }

    /// ftp_mlsd_parse_line
    pub(super) fn mlsd_parse_line(&mut self, input: &[u8]) -> Option<PhpArray> {
        let mut facts = PhpArray::new();
        let Some(sp) = input.iter().position(|&b| b == b' ') else {
            self.warn("Missing pathname in MLSD response");
            return None;
        };
        // Extract pathname
        facts.insert(key(b"name"), Value::str(&input[sp + 1..]));
        let mut rest = &input[..sp];
        while !rest.is_empty() {
            // Find end of fact, separate fact key and value
            let semi = rest.iter().position(|&b| b == b';');
            let fact = semi.and_then(|semi| {
                let eq = rest[..semi].iter().position(|&b| b == b'=')?;
                Some((eq, semi))
            });
            let Some((eq, semi)) = fact else {
                self.warn("Malformed fact in MLSD response");
                return None;
            };
            facts.insert(key(&rest[..eq]), Value::str(&rest[eq + 1..semi]));
            rest = &rest[semi + 1..];
        }
        Some(facts)
    }

    /// ftp_type
    fn set_type(&mut self, type_: i64) -> bool {
        if type_ == self.ftp.type_.get() {
            return true;
        }
        let c: &[u8] = if type_ == FTPTYPE_ASCII { b"A" } else { b"I" };
        if !self.expect(b"TYPE", Some(c), &[200]) {
            return false;
        }
        self.ftp.type_.set(type_);
        true
    }

    /// ftp_pasv
    pub(super) fn pasv(&mut self, pasv: bool) -> bool {
        let ftp = self.ftp.clone();
        if pasv && ftp.pasv.get() == 2 {
            return true;
        }
        ftp.pasv.set(0);
        if !pasv {
            return true;
        }
        let Ok(mut addr) = sock_addr(ftp.fd, true) else {
            return false;
        };
        if addr.family() == libc::AF_INET6 {
            // try EPSV first
            if !self.command(b"EPSV", None) {
                return false;
            }
            if ftp.resp.get() == 229 {
                // parse out the port
                let Some(port) = epsv_port(&ftp.inbuf()) else {
                    return false;
                };
                addr.set_port(port);
                ftp.pasvaddr.set(Some((addr.storage, addr.len)));
                ftp.pasv.set(2);
                return true;
            }
        }

        // fall back to PASV
        if !self.expect(b"PASV", None, &[227]) {
            return false;
        }
        // parse out the IP and port
        let text = [ftp.inbuf(), vec![0]].concat();
        let start = text.iter().position(|b| b.is_ascii_digit());
        let mut b = [0 as c_ulong; 6];
        let n = start.map_or(0, |i| unsafe {
            let [b0, b1, b2, b3, b4, b5] = &mut b;
            libc::sscanf(
                text[i..].as_ptr().cast(),
                c"%lu,%lu,%lu,%lu,%lu,%lu".as_ptr(),
                b0 as *mut c_ulong,
                b1 as *mut c_ulong,
                b2 as *mut c_ulong,
                b3 as *mut c_ulong,
                b4 as *mut c_ulong,
                b5 as *mut c_ulong,
            )
        });
        if n != 6 {
            return false;
        }
        let c = b.map(|n| n as u8);
        // (C writes a sockaddr_in over the peer's address, whose family it
        // keeps.)
        unsafe {
            let sin = &mut *(&mut addr.storage as *mut _ as *mut libc::sockaddr_in);
            if ftp.usepasvaddress.get() {
                sin.sin_addr.s_addr = u32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
            }
            sin.sin_port = u16::from_ne_bytes([c[4], c[5]]);
        }
        ftp.pasvaddr.set(Some((addr.storage, addr.len)));
        ftp.pasv.set(2);
        true
    }

    // ---- transfers ----

    fn stream_write(&mut self, stream: &Value, data: &[u8]) -> bool {
        if data.is_empty() {
            return true;
        }
        let n = self.host.stream_write(stream, data);
        let r = crate::flush_stream_diags(self.host, self.fname);
        self.keep(r);
        n == Some(data.len())
    }

    /// `REST` with a resume position, when there is one.
    fn rest(&mut self, pos: i64) -> bool {
        pos <= 0 || self.expect(b"REST", Some(pos.to_string().as_bytes()), &[350])
    }

    /// Opens the data connection and starts the transfer `cmd`.
    fn start(&mut self, cmd: &[u8], path: &[u8], type_: i64, pos: i64) -> Option<Rc<Data>> {
        if !self.set_type(type_) {
            return None;
        }
        let data = self.getdata()?;
        if !self.rest(pos) || !self.expect(cmd, Some(path), &[150, 125]) {
            return None;
        }
        self.data_accept(&data).then_some(data)
    }

    /// Runs a transfer with `ftp->in_use` set and the data connection closed
    /// after it, and checks the final response.
    fn transfer(&mut self, ok: &[i32], f: impl FnOnce(&mut Self) -> bool) -> bool {
        if self.ftp.in_use.get() {
            self.in_use_warning();
            return false;
        }
        self.ftp.in_use.set(true);
        let mut done = f(self);
        self.data_close();
        done = done && self.response(ok);
        self.ftp.in_use.set(false);
        done
    }

    /// ftp_get
    pub(super) fn get(&mut self, out: &Value, path: &[u8], type_: i64, resumepos: i64) -> bool {
        self.transfer(&[226, 250], |op| {
            let Some(data) = op.start(b"RETR", path, type_, resumepos) else {
                return false;
            };
            let mut buf = vec![0u8; FTP_BUFSIZE];
            let mut pending_cr = false;
            loop {
                let n = op.recv(Some(&data), &mut buf);
                if n < 0 {
                    return false;
                }
                if n == 0 {
                    break;
                }
                let rcvd = &buf[..n as usize];
                if type_ != FTPTYPE_ASCII {
                    if !op.stream_write(out, rcvd) {
                        return false;
                    }
                    continue;
                }
                let mut ptr = rcvd;
                if pending_cr {
                    pending_cr = false;
                    if ptr[0] == b'\n' {
                        op.stream_write(out, b"\n");
                        ptr = &ptr[1..];
                    } else {
                        op.stream_write(out, b"\r");
                    }
                }
                while let Some(s) = ptr.iter().position(|&b| b == b'\r') {
                    match ptr.get(s + 1) {
                        Some(b'\n') => {
                            op.stream_write(out, &ptr[..s]);
                            op.stream_write(out, b"\n");
                            ptr = &ptr[s + 2..];
                        }
                        Some(_) => {
                            op.stream_write(out, &ptr[..s + 1]);
                            ptr = &ptr[s + 1..];
                        }
                        None => {
                            op.stream_write(out, &ptr[..s]);
                            pending_cr = true;
                            ptr = &[];
                        }
                    }
                }
                op.stream_write(out, ptr);
            }
            if pending_cr {
                op.stream_write(out, b"\r");
            }
            true
        })
    }

    /// ftp_send_stream_to_data_socket
    fn send_stream(&mut self, data: &Data, stream: &Value, type_: i64, once: bool) -> bool {
        if type_ == FTPTYPE_ASCII {
            let mut buf: Vec<u8> = Vec::with_capacity(FTP_BUFSIZE);
            while !self.host.stream_eof(stream) {
                // (php_stream_get_line's maxlen counts the NUL.)
                let max = FTP_BUFSIZE - buf.len() - 1;
                let line = self.host.stream_gets_max(stream, max);
                let r = crate::flush_stream_diags(self.host, self.fname);
                self.keep(r);
                let Some(line) = line.filter(|l| !l.is_empty()) else {
                    break;
                };
                buf.extend_from_slice(&line);
                // Replace \n with \r\n
                if buf.last() == Some(&b'\n') {
                    buf.pop();
                    buf.extend_from_slice(b"\r\n");
                }
                // If less than 2 bytes remain, either the buffer is
                // completely full or there is a single byte left to put a
                // '\0' which isn't really useful, in this case send and reset
                // the buffer.
                if FTP_BUFSIZE - buf.len() < 2 {
                    if !self.send(Some(data), &buf) {
                        return false;
                    }
                    buf.clear();
                    if once {
                        break;
                    }
                }
            }
            return buf.is_empty() || self.send(Some(data), &buf);
        }
        while !self.host.stream_eof(stream) {
            let read = self.host.stream_read(stream, FTP_BUFSIZE as i64);
            let r = crate::flush_stream_diags(self.host, self.fname);
            self.keep(r);
            match read {
                None => return false,
                Some(b) if b.is_empty() => break,
                Some(b) => {
                    if !self.send(Some(data), &b) {
                        return false;
                    }
                }
            }
            if once {
                break;
            }
        }
        true
    }

    /// ftp_put and ftp_append (`cmd` is STOR or APPE)
    pub(super) fn put(
        &mut self,
        cmd: &[u8],
        path: &[u8],
        stream: &Value,
        type_: i64,
        startpos: i64,
    ) -> bool {
        self.transfer(&[226, 250, 200], |op| {
            let Some(data) = op.start(cmd, path, type_, startpos) else {
                return false;
            };
            op.send_stream(&data, stream, type_, false)
        })
    }

    /// ftp_size
    pub(super) fn size(&mut self, path: &[u8]) -> i64 {
        if !self.set_type(FTPTYPE_IMAGE) || !self.expect(b"SIZE", Some(path), &[213]) {
            return -1;
        }
        let text = [self.ftp.inbuf(), vec![0]].concat();
        // ZEND_ATOL
        unsafe { libc::strtoll(text.as_ptr().cast(), ptr::null_mut(), 10) }
    }

    /// ftp_mdtm
    pub(super) fn mdtm(&mut self, path: &[u8]) -> i64 {
        if !self.expect(b"MDTM", Some(path), &[213]) {
            return -1;
        }
        // parse out the timestamp
        let text = [self.ftp.inbuf(), vec![0]].concat();
        let Some(i) = text.iter().position(|b| b.is_ascii_digit()) else {
            return -1;
        };
        unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            let n = libc::sscanf(
                text[i..].as_ptr().cast(),
                c"%4d%2d%2d%2d%2d%2d".as_ptr(),
                &mut tm.tm_year as *mut c_int,
                &mut tm.tm_mon as *mut c_int,
                &mut tm.tm_mday as *mut c_int,
                &mut tm.tm_hour as *mut c_int,
                &mut tm.tm_min as *mut c_int,
                &mut tm.tm_sec as *mut c_int,
            );
            if n != 6 {
                return -1;
            }
            tm.tm_year -= 1900;
            tm.tm_mon -= 1;
            // figure out the GMT offset
            let stamp = libc::time(ptr::null_mut());
            let mut gmt: libc::tm = std::mem::zeroed();
            if libc::gmtime_r(&stamp, &mut gmt).is_null() {
                return -1;
            }
            gmt.tm_isdst = -1;
            // apply the GMT offset
            tm.tm_sec += (stamp - libc::mktime(&mut gmt)) as c_int;
            tm.tm_isdst = gmt.tm_isdst;
            libc::mktime(&mut tm)
        }
    }

    /// ftp_delete
    pub(super) fn delete(&mut self, path: &[u8]) -> bool {
        self.expect(b"DELE", Some(path), &[250])
    }

    /// ftp_rename
    pub(super) fn rename(&mut self, src: &[u8], dest: &[u8]) -> bool {
        self.expect(b"RNFR", Some(src), &[350]) && self.expect(b"RNTO", Some(dest), &[250])
    }

    /// ftp_site
    pub(super) fn site(&mut self, cmd: &[u8]) -> bool {
        self.command(b"SITE", Some(cmd)) && (200..300).contains(&self.ftp.resp.get())
    }

    // ---- sockets ----

    /// The TLS handle a send or receive goes through: the control
    /// connection's (`data` is None) or the data connection's.
    fn tls(&self, data: Option<&Data>) -> Option<*mut ssl::SSL> {
        let f = &self.ftp;
        if !f.use_ssl {
            return None;
        }
        match data {
            None => f.ssl_active.get().then(|| f.ssl_handle.get()),
            Some(d) => (f.use_ssl_for_data.get() && d.ssl_active.get()).then(|| d.ssl_handle.get()),
        }
    }

    fn socket(&self, data: Option<&Data>) -> RawFd {
        data.map_or(self.ftp.fd, |d| d.fd.get())
    }

    /// single_send
    fn single_send(&mut self, data: Option<&Data>, buf: &[u8]) -> isize {
        let fd = self.socket(data);
        let Some(handle) = self.tls(data) else {
            loop {
                let n = unsafe { libc::send(fd, buf.as_ptr().cast(), buf.len(), 0) };
                if n != -1 || errno() != libc::EINTR {
                    return n;
                }
            }
        };
        loop {
            let len = buf.len().min(c_int::MAX as usize) as c_int;
            let ret = unsafe { ssl::SSL_write(handle, buf.as_ptr().cast(), len) };
            match unsafe { ssl::SSL_get_error(handle, ret) } {
                ssl::SSL_ERROR_NONE => return ret as isize,
                ssl::SSL_ERROR_ZERO_RETURN => {
                    unsafe { ssl::SSL_shutdown(handle) };
                    return 0;
                }
                ssl::SSL_ERROR_WANT_READ | ssl::SSL_ERROR_WANT_CONNECT => {
                    if pollfd_for_ms(fd, libc::POLLOUT, 300) <= 0 {
                        return 0;
                    }
                }
                _ => {
                    self.warn("SSL write failed");
                    return -1;
                }
            }
        }
    }

    /// my_send: whether all of `buf` went out.
    fn send(&mut self, data: Option<&Data>, buf: &[u8]) -> bool {
        let mut rest = buf;
        while !rest.is_empty() {
            let timeout = self.ftp.timeout_sec.get() * 1000;
            if let Err(e) = my_poll(self.socket(data), libc::POLLOUT, timeout) {
                self.warn(strerror(e));
                return false;
            }
            let sent = self.single_send(data, rest);
            if sent == -1 {
                return false;
            }
            rest = &rest[sent as usize..];
        }
        true
    }

    /// my_recv
    fn recv(&mut self, data: Option<&Data>, buf: &mut [u8]) -> isize {
        let fd = self.socket(data);
        if let Err(e) = my_poll(fd, POLLREADABLE, self.ftp.timeout_sec.get() * 1000) {
            self.warn(strerror(e));
            return -1;
        }
        let Some(handle) = self.tls(data) else {
            loop {
                let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
                if n != -1 || errno() != libc::EINTR {
                    return n;
                }
            }
        };
        loop {
            let nr = unsafe { ssl::SSL_read(handle, buf.as_mut_ptr().cast(), buf.len() as c_int) };
            match unsafe { ssl::SSL_get_error(handle, nr) } {
                ssl::SSL_ERROR_NONE => return nr as isize,
                ssl::SSL_ERROR_ZERO_RETURN => {
                    unsafe { ssl::SSL_shutdown(handle) };
                    return nr as isize;
                }
                ssl::SSL_ERROR_WANT_READ | ssl::SSL_ERROR_WANT_CONNECT => {
                    if pollfd_for_ms(fd, POLLIN_PRI, 300) <= 0 {
                        return nr as isize;
                    }
                }
                _ => {
                    self.warn("SSL read failed");
                    return -1;
                }
            }
        }
    }

    /// data_available and data_writeable
    fn data_ready(&mut self, fd: RawFd, events: i16) -> bool {
        if let Err(e) = my_poll(fd, events, 1000) {
            self.warn(strerror(e));
            return false;
        }
        true
    }

    /// `"%s failed: %s (%d)"` of errno.
    fn sys_warning(&mut self, what: &str) {
        self.failed(what, errno());
    }

    fn failed(&mut self, what: &str, e: c_int) {
        self.warn(format!("{what} failed: {} ({e})", strerror(e)));
    }

    /// ftp_getdata: the data connection, also `ftp->data`.
    fn getdata(&mut self) -> Option<Rc<Data>> {
        // ask for a passive connection if we need one
        if self.ftp.pasv.get() != 0 && !self.pasv(true) {
            return None;
        }
        let family = self.ftp.localaddr.family();
        // bind/listen
        let fd = unsafe { libc::socket(family, libc::SOCK_STREAM, 0) };
        if fd == -1 {
            self.sys_warning("socket()");
            return None;
        }
        let data = Rc::new(Data {
            listener: Cell::new(-1),
            fd: Cell::new(-1),
            ssl_handle: Cell::new(ptr::null_mut()),
            ssl_active: Cell::new(false),
        });
        if self.ftp.pasv.get() != 0 {
            // passive connection handler: clear the ready status, connect
            self.ftp.pasv.set(1);
            let addr = self.ftp.pasvaddr.get();
            let r = addr.map_or(Err(libc::EADDRNOTAVAIL), |(storage, len)| {
                let timeout = (self.ftp.timeout_sec.get(), 0);
                connect_socket(fd, &Addr { storage, len }, false, Some(timeout))
            });
            if r.is_err() {
                // (errno, which a connection refused later leaves at
                // EINPROGRESS)
                self.sys_warning("php_connect_nonb()");
                closesocket(fd);
                return None;
            }
            data.fd.set(fd);
        } else {
            // active (normal) connection
            if !self.listen(fd, family) {
                closesocket(fd);
                return None;
            }
            data.listener.set(fd);
        }
        // (A data connection still there is not closed by C.)
        let old = self.ftp.data.replace(Some(data.clone()));
        drop(old);
        Some(data)
    }

    /// The active part of ftp_getdata: listens and tells the server where.
    fn listen(&mut self, fd: RawFd, family: c_int) -> bool {
        // bind to a local address (php_any_addr)
        let mut any = Addr {
            storage: unsafe { std::mem::zeroed() },
            len: 0,
        };
        any.storage.ss_family = family as libc::sa_family_t;
        any.set_port(0);
        if unsafe { libc::bind(fd, any.ptr(), any.len) } != 0 {
            self.sys_warning("bind()");
            return false;
        }
        let bound = match sock_addr(fd, false) {
            Ok(a) => a,
            Err(_) => {
                self.sys_warning("getsockname()");
                return false;
            }
        };
        if unsafe { libc::listen(fd, 5) } != 0 {
            self.sys_warning("listen()");
            return false;
        }
        let local = &self.ftp.localaddr.storage as *const libc::sockaddr_storage;
        if family == libc::AF_INET6 {
            // need to use EPRT
            let (ip, port) = unsafe {
                let l = &*(local as *const libc::sockaddr_in6);
                let b = &*(&bound.storage as *const _ as *const libc::sockaddr_in6);
                (l.sin6_addr.s6_addr, u16::from_be(b.sin6_port))
            };
            let ip = crate::main::network::ntop(&ip).unwrap_or_default();
            let arg = [b"|2|", &ip[..], format!("|{port}|").as_bytes()].concat();
            return self.expect(b"EPRT", Some(&arg), &[200]);
        }
        // send the PORT
        let (ip, port) = unsafe {
            let l = &*(local as *const libc::sockaddr_in);
            let b = &*(&bound.storage as *const _ as *const libc::sockaddr_in);
            (l.sin_addr.s_addr.to_ne_bytes(), b.sin_port.to_ne_bytes())
        };
        let arg = format!(
            "{},{},{},{},{},{}",
            ip[0], ip[1], ip[2], ip[3], port[0], port[1]
        );
        self.expect(b"PORT", Some(arg.as_bytes()), &[200])
    }

    /// data_accept
    fn data_accept(&mut self, data: &Data) -> bool {
        if data.fd.get() == -1 {
            let listener = data.listener.get();
            let timeout = self.ftp.timeout_sec.get() * 1000;
            let fd = if let Err(e) = my_poll(listener, POLLREADABLE, timeout) {
                self.warn(strerror(e));
                -1
            } else {
                unsafe { libc::accept(listener, ptr::null_mut(), ptr::null_mut()) }
            };
            data.fd.set(fd);
            closesocket(listener);
            data.listener.set(-1);
            if fd == -1 {
                return false;
            }
        }

        // now enable ssl if we need to
        let ftp = self.ftp.clone();
        if !ftp.use_ssl || !ftp.use_ssl_for_data.get() {
            return true;
        }
        let control = ftp.ssl_handle.get();
        unsafe {
            let ctx = if control.is_null() {
                ptr::null_mut()
            } else {
                ssl::SSL_get_SSL_CTX(control)
            };
            if ctx.is_null() {
                self.warn("data_accept: failed to retrieve the existing SSL context");
                return false;
            }
            let handle = ssl::SSL_new(ctx);
            if handle.is_null() {
                self.warn("data_accept: failed to create the SSL handle");
                return false;
            }
            ssl::SSL_set_fd(handle, data.fd.get());
            if ftp.old_ssl.get() {
                ssl::SSL_copy_session_id(handle, control);
            }
            // get the session from the control connection so we can re-use it
            let session = ftp.last_ssl_session.get();
            if session.is_null() {
                self.warn(
                    "data_accept: failed to retrieve the existing SSL session from the control \
                     connection. The server does not support TLS session resumption on the data \
                     connection, which is necessary to protect against session data stealing. \
                     PHP does not support such configuration.",
                );
                ssl::SSL_free(handle);
                return false;
            }
            // and set it on the data connection
            self.set_app_data(handle);
            if ssl::SSL_set_session(handle, session) == 0 {
                self.warn("data_accept: failed to set the existing SSL session");
                ssl::SSL_free(handle);
                return false;
            }
            if !self.handshake(
                handle,
                data.fd.get(),
                "data_accept: SSL/TLS handshake failed",
            ) {
                return false;
            }
            data.ssl_handle.set(handle);
            data.ssl_active.set(true);
        }
        true
    }

    /// ftp_genlist
    pub(super) fn genlist(&mut self, cmd: &[u8], path: &[u8]) -> Option<Vec<Vec<u8>>> {
        if self.ftp.in_use.get() {
            self.in_use_warning();
            return None;
        }
        // (php_stream_fopen_tmpfile)
        self.host.consume_resource_ids(1);
        let text = self.genlist_text(cmd, path);
        self.data_close();
        let text = match text? {
            // some servers don't open a ftp-data connection if the directory
            // is empty
            None => return Some(Vec::new()),
            Some(t) => t,
        };
        let mut lines = Vec::new();
        let mut start = 0;
        for i in 1..text.len() {
            if text[i] == b'\n' && text[i - 1] == b'\r' {
                lines.push(c_text(&text[start..i - 1]).to_vec());
                start = i + 1;
            }
        }
        self.response(&[226, 250]).then_some(lines)
    }

    /// The listing's text; `Some(None)` when the server sent none.
    fn genlist_text(&mut self, cmd: &[u8], path: &[u8]) -> Option<Option<Vec<u8>>> {
        if !self.set_type(FTPTYPE_ASCII) {
            return None;
        }
        let data = self.getdata()?;
        if !self.expect(cmd, Some(path), &[150, 125, 226]) {
            return None;
        }
        if self.ftp.resp.get() == 226 {
            return Some(None);
        }
        if !self.data_accept(&data) {
            return None;
        }
        let mut text = Vec::new();
        let mut buf = vec![0u8; FTP_BUFSIZE];
        loop {
            match self.recv(Some(&data), &mut buf) {
                0 => return Some(Some(text)),
                n if n < 0 => return None,
                n => text.extend_from_slice(&buf[..n as usize]),
            }
        }
    }

    // ---- "nonblocking" transfers ----

    /// ftp_nb_get
    pub(super) fn nb_get(&mut self, out: &Value, path: &[u8], type_: i64, pos: i64) -> i64 {
        if self.ftp.in_use.get() {
            self.in_use_warning();
            return PHP_FTP_FAILED;
        }
        if self.ftp.data.borrow().is_some() {
            // If there is a transfer in action, abort it. If we don't, we
            // get an invalid state and memory leaks when the new connection
            // gets opened.
            self.data_close();
            if !self.response(&[226, 250]) {
                return PHP_FTP_FAILED;
            }
        }
        if self.start(b"RETR", path, type_, pos).is_none() {
            self.data_close();
            return PHP_FTP_FAILED;
        }
        self.nb_start(out);
        self.nb_continue_read()
    }

    fn nb_start(&mut self, stream: &Value) {
        *self.ftp.stream.borrow_mut() = Some(stream.clone());
        self.ftp.lastch.set(0);
        self.ftp.nb.set(true);
    }

    /// The end of a nonblocking step.
    fn nb_end(&mut self, ret: i64) -> i64 {
        if ret != PHP_FTP_MOREDATA {
            self.ftp.nb.set(false);
        }
        self.ftp.in_use.set(false);
        ret
    }

    /// The data connection and stream of the running transfer.
    fn nb_state(&self) -> Option<(Rc<Data>, Value)> {
        let data = self.ftp.data.borrow().clone()?;
        let stream = self.ftp.stream.borrow().clone()?;
        Some((data, stream))
    }

    /// The final response of a nonblocking transfer.
    fn nb_finish(&mut self) -> i64 {
        self.data_close();
        let ok = self.response(&[226, 250]);
        self.nb_end(if ok { PHP_FTP_FINISHED } else { PHP_FTP_FAILED })
    }

    fn nb_failed(&mut self) -> i64 {
        self.data_close();
        self.nb_end(PHP_FTP_FAILED)
    }

    /// ftp_nb_continue_read
    pub(super) fn nb_continue_read(&mut self) -> i64 {
        if self.ftp.in_use.get() {
            self.in_use_warning();
            return PHP_FTP_FAILED;
        }
        let Some((data, stream)) = self.nb_state() else {
            return PHP_FTP_FAILED;
        };
        // check if there is already more data
        if !self.data_ready(data.fd.get(), POLLREADABLE) {
            return PHP_FTP_MOREDATA;
        }
        self.ftp.in_use.set(true);
        let ascii = self.ftp.type_.get() == FTPTYPE_ASCII;
        let mut lastch = self.ftp.lastch.get();
        let mut buf = vec![0u8; FTP_BUFSIZE];
        let n = self.recv(Some(&data), &mut buf);
        if n < 0 {
            return self.nb_failed();
        }
        if n > 0 {
            let rcvd = &buf[..n as usize];
            if ascii {
                for &c in rcvd {
                    if lastch == b'\r' && c != b'\n' {
                        self.stream_write(&stream, b"\r");
                    }
                    if c != b'\r' {
                        self.stream_write(&stream, &[c]);
                    }
                    lastch = c;
                }
            } else if !self.stream_write(&stream, rcvd) {
                return self.nb_failed();
            }
            self.ftp.lastch.set(lastch);
            return self.nb_end(PHP_FTP_MOREDATA);
        }
        if ascii && lastch == b'\r' {
            self.stream_write(&stream, b"\r");
        }
        self.nb_finish()
    }

    /// ftp_nb_put
    pub(super) fn nb_put(&mut self, path: &[u8], stream: &Value, type_: i64, pos: i64) -> i64 {
        if self.ftp.in_use.get() {
            self.in_use_warning();
            return PHP_FTP_FAILED;
        }
        if self.start(b"STOR", path, type_, pos).is_none() {
            self.data_close();
            return PHP_FTP_FAILED;
        }
        self.nb_start(stream);
        self.nb_continue_write()
    }

    /// ftp_nb_continue_write
    pub(super) fn nb_continue_write(&mut self) -> i64 {
        if self.ftp.in_use.get() {
            self.in_use_warning();
            return PHP_FTP_FAILED;
        }
        let Some((data, stream)) = self.nb_state() else {
            return PHP_FTP_FAILED;
        };
        // check if we can write more data
        if !self.data_ready(data.fd.get(), libc::POLLOUT) {
            return PHP_FTP_MOREDATA;
        }
        self.ftp.in_use.set(true);
        let type_ = self.ftp.type_.get();
        if !self.send_stream(&data, &stream, type_, true) {
            return self.nb_failed();
        }
        if !self.host.stream_eof(&stream) {
            return self.nb_end(PHP_FTP_MOREDATA);
        }
        self.nb_finish()
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        // (Only one that another data connection replaced has these.)
        for fd in [self.listener.get(), self.fd.get()] {
            if fd != -1 {
                closesocket(fd);
            }
        }
        if self.ssl_active.get() {
            unsafe { ssl::SSL_free(self.ssl_handle.get()) };
        }
    }
}

/// The port of an EPSV response (`(|||6446|)`).
fn epsv_port(text: &[u8]) -> Option<u16> {
    let mut at = text.iter().position(|&b| b == b'(')? + 1;
    let delimiter = *text.get(at)?;
    let mut n = 0;
    while n < 3 && at < text.len() {
        if text[at] == delimiter {
            n += 1;
        }
        at += 1;
    }
    let rest = [&text[at..], b"\0"].concat();
    let mut end = ptr::null_mut();
    let port = unsafe { libc::strtoul(rest.as_ptr().cast(), &mut end, 10) };
    let used = end as usize - rest.as_ptr() as usize;
    (used > 0 && rest[used] == delimiter).then_some(port as u16)
}
