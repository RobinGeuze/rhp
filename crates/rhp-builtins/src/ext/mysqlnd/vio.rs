//! Port of mysqlnd_vio.c: the connection's stream. php opens it through its
//! stream layer and takes it out of the resource lists again, so the stream
//! belongs to the connection; here it is one of main/streams' [`FdStream`]s
//! that was never registered.

use std::os::fd::RawFd;

use rhp_values::Value;

use super::alloc::{self, Block, MndStr};
use super::enum_n_def::*;
use super::statistics::Stats;
use super::structs::{Cx, ErrorInfo};
use super::tables::STAT_BYTES_RECEIVED;
use crate::ext::openssl::xp_ssl;
use crate::main::streams::plain_wrapper::{self, FdStream};
use crate::main::streams::xp_socket::{self, Opened};

/// `MYSQLND_VIO_OPTIONS`.
#[derive(Default)]
pub(crate) struct VioOptions {
    pub(crate) timeout_connect: u32,
    pub(crate) timeout_read: u32,
    pub(crate) net_read_buffer_size: u32,
    pub(crate) ssl_key: Option<MndStr>,
    pub(crate) ssl_cert: Option<MndStr>,
    pub(crate) ssl_ca: Option<MndStr>,
    pub(crate) ssl_capath: Option<MndStr>,
    pub(crate) ssl_cipher: Option<MndStr>,
    pub(crate) ssl_passphrase: Option<MndStr>,
    pub(crate) ssl_verify_peer: Option<SslPeer>,
}

/// `MYSQLND_VIO`.
pub(crate) struct Vio {
    stream: Option<Box<FdStream>>,
    /// The stream's read buffer: what one read of it returned, and how much
    /// of that was used.
    rbuf: Vec<u8>,
    rpos: usize,
    /// The stream's `chunk_size`: the read buffer size when it was opened.
    chunk_size: usize,
    pub(crate) ssl: bool,
    pub(crate) options: VioOptions,
    _block: Block,
}

impl Vio {
    /// `mysqlnd_vio::init`, with the two ini settings.
    pub(crate) fn new(net_read_buffer_size: u32, net_read_timeout: u32, persistent: bool) -> Vio {
        Vio {
            stream: None,
            rbuf: Vec::new(),
            rpos: 0,
            chunk_size: 0,
            ssl: false,
            options: VioOptions {
                timeout_read: net_read_timeout,
                net_read_buffer_size,
                ..VioOptions::default()
            },
            _block: Block::pecalloc(alloc::SIZEOF_VIO, persistent),
        }
    }

    /// `mysqlnd_vio::network_read`: fills `buffer`, however many reads that
    /// takes; each waits at most the read timeout.
    pub(crate) fn network_read(&mut self, buffer: &mut [u8], stats: &Stats) -> Status {
        let count = buffer.len();
        let mut done = 0;
        while done < count {
            if self.rpos == self.rbuf.len() {
                let chunk = self.chunk_size;
                // A buffer of no bytes reads nothing, in the C too.
                let stream = self.stream.as_mut().filter(|_| chunk != 0);
                match stream.and_then(|s| s.read(chunk)) {
                    Some(data) if !data.is_empty() => {
                        self.rbuf = data;
                        self.rpos = 0;
                    }
                    _ => break,
                }
            }
            let n = (self.rbuf.len() - self.rpos).min(count - done);
            buffer[done..done + n].copy_from_slice(&self.rbuf[self.rpos..self.rpos + n]);
            self.rpos += n;
            done += n;
        }
        self.drop_stream_errors();
        stats.inc_by(STAT_BYTES_RECEIVED, done as u64);
        if done == count {
            Ok(())
        } else {
            Err(Fail)
        }
    }

    /// `mysqlnd_vio::network_write`: `php_stream_write`'s result.
    pub(crate) fn network_write(&mut self, buffer: &[u8]) -> isize {
        let n = self.stream.as_mut().and_then(|s| s.write(buffer));
        self.drop_stream_errors();
        n.map_or(-1, |n| n as isize)
    }

    /// `PHP_STREAM_FLAG_SUPPRESS_ERRORS`: no notice for a failed send. What
    /// OpenSSL reports stays queued for [`Vio::take_tls_errors`].
    fn drop_stream_errors(&mut self) {
        if let Some(s) = &mut self.stream {
            s.take_send_error();
        }
    }

    /// Whether OpenSSL's warnings are waiting to be raised.
    pub(crate) fn has_tls_errors(&self) -> bool {
        self.ssl && plain_wrapper::has_diags()
    }

    /// `mysqlnd_vio::connect`'s `get_open_stream`: whether `scheme` can be
    /// opened. `pipe://` is for Windows.
    pub(crate) fn valid_scheme(scheme: &[u8], error_info: &ErrorInfo) -> Status {
        let is = |p: &[u8]| scheme.len() > p.len() && scheme.starts_with(p);
        if is(b"tcp://") || is(b"unix://") {
            return Ok(());
        }
        error_info.set_client_error(
            CR_CONNECTION_ERROR,
            UNKNOWN_SQLSTATE,
            "No handler for this scheme",
        );
        Err(Fail)
    }

    /// `mysqlnd_vio::set_stream` and `post_connect_set_opt`.
    pub(crate) fn set_stream(&mut self, mut stream: Box<FdStream>, scheme: &[u8]) {
        if self.options.timeout_read != 0 {
            stream.set_timeout(Some((i64::from(self.options.timeout_read), 0)));
        }
        if let Some(fd) = stream.raw_fd().filter(|_| scheme.starts_with(b"tcp://")) {
            xp_socket::setsockopt_int(fd, libc::IPPROTO_TCP, libc::TCP_NODELAY, 1);
            xp_socket::setsockopt_int(fd, libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
        }
        self.rbuf = Vec::new();
        self.rpos = 0;
        self.chunk_size = self.options.net_read_buffer_size as usize;
        self.stream = Some(stream);
    }

    /// `mysqlnd_vio::close_stream`.
    pub(crate) fn close_stream(&mut self) {
        if let Some(mut s) = self.stream.take() {
            s.close();
        }
        self.rbuf = Vec::new();
        self.rpos = 0;
    }

    /// `mysqlnd_vio::has_valid_stream`.
    pub(crate) fn has_valid_stream(&self) -> bool {
        self.stream.is_some()
    }

    /// The label of the stream's ops.
    pub(crate) fn stream_label(&self) -> &'static str {
        self.stream
            .as_ref()
            .and_then(|s| s.sock())
            .map_or("", |s| s.stream_type)
    }

    /// `php_stream_cast(PHP_STREAM_AS_FD_FOR_SELECT)`.
    pub(crate) fn fd(&self) -> Option<RawFd> {
        self.stream.as_ref().and_then(|s| s.raw_fd())
    }

    /// Takes the stream out to work on it with the connection not borrowed.
    pub(crate) fn take_stream(&mut self) -> Option<Box<FdStream>> {
        self.stream.take()
    }

    pub(crate) fn put_stream(&mut self, stream: Box<FdStream>) {
        self.stream = Some(stream);
    }

    /// The first half of `mysqlnd_vio::enable_ssl`: the stream context.
    pub(crate) fn ssl_context(&mut self) -> xp_ssl::Opts {
        let o = &mut self.options;
        let mut any_flag = false;
        let mut opts = xp_ssl::Opts::default();
        let mut set = |name: &str, v: &Option<MndStr>| {
            if let Some(v) = v {
                opts = std::mem::take(&mut opts).with(name, Value::str(&**v));
                any_flag = true;
            }
        };
        set("local_pk", &o.ssl_key);
        set("local_cert", &o.ssl_cert);
        if o.ssl_key.is_none() {
            set("local_pk", &o.ssl_cert);
        }
        set("cafile", &o.ssl_ca);
        set("capath", &o.ssl_capath);
        set("passphrase", &o.ssl_passphrase);
        set("ciphers", &o.ssl_cipher);
        // MYSQLND_SSL_PEER_DEFAULT: a server is verified (the default action)
        // once anything about TLS was given.
        let peer = match o.ssl_verify_peer {
            Some(SslPeer::Verify) => SslPeer::Verify,
            Some(SslPeer::DontVerify) => SslPeer::DontVerify,
            _ if any_flag => SslPeer::Verify,
            _ => SslPeer::DontVerify,
        };
        o.ssl_verify_peer = Some(peer);
        let verify = Value::Bool(peer == SslPeer::Verify);
        opts = opts
            .with("verify_peer", verify.clone())
            .with("verify_peer_name", verify);
        if peer == SslPeer::DontVerify {
            opts = opts.with("allow_self_signed", Value::Bool(true));
        }
        opts
    }

    /// The end of `mysqlnd_vio::enable_ssl`.
    pub(crate) fn ssl_enabled(&mut self) {
        self.ssl = true;
        // Whatever was sent in the clear behind the greeting is not the
        // answer to anything.
        self.rbuf = Vec::new();
        self.rpos = 0;
        let timeout = i64::from(self.options.timeout_read);
        if let Some(s) = self.stream.as_mut().filter(|_| timeout != 0) {
            s.set_timeout(Some((timeout, 0)));
        }
    }

    /// `mysqlnd_vio::free_contents`: the TLS options (not the passphrase).
    pub(crate) fn free_contents(&mut self) {
        let o = &mut self.options;
        o.ssl_key = None;
        o.ssl_cert = None;
        o.ssl_ca = None;
        o.ssl_capath = None;
        o.ssl_cipher = None;
    }
}

/// `mysqlnd_vio::open_tcp_or_unix`. The connection is not borrowed: a
/// warning on the way may run PHP code.
pub(crate) fn open_tcp_or_unix(
    cx: &mut Cx,
    scheme: &[u8],
    timeout_connect: u32,
    error_info: &ErrorInfo,
) -> Option<Box<FdStream>> {
    let timeout = match timeout_connect {
        0 => (xp_socket::default_socket_timeout(cx.host), 0),
        t => (i64::from(t), 0),
    };
    let opened = xp_socket::xport_client_held(
        cx.host,
        cx.fname,
        scheme,
        true,
        false,
        timeout,
        &Value::Null,
    );
    // The stream was a resource for a moment, also one that did not connect.
    cx.host.consume_resource_ids(1);
    let errstr = match cx.hold(opened) {
        Some(Opened::Ok(stream)) => return Some(stream),
        Some(Opened::Fail { text, .. }) => text,
        None => None,
    };
    error_info.set_client_error(
        CR_CONNECTION_ERROR,
        UNKNOWN_SQLSTATE,
        errstr
            .as_deref()
            .unwrap_or("Unknown error while connecting"),
    );
    None
}

/// `php_stream_xport_crypto_setup` and `_enable` with
/// `STREAM_CRYPTO_METHOD_TLS_CLIENT`.
pub(crate) fn enable_crypto(cx: &mut Cx, stream: &mut FdStream, opts: &xp_ssl::Opts) -> bool {
    /// `STREAM_CRYPTO_METHOD_TLS_CLIENT`: TLS 1.0 to 1.3.
    const METHOD: i64 = 1 << 3 | 1 << 4 | 1 << 5 | 1 << 6 | 1;
    // The stream context that holds the options.
    cx.host.consume_resource_ids(1);
    let r = xp_ssl::crypto_with_opts(cx.host, stream, &Value::Null, opts, METHOD);
    let ok = cx.hold(r).unwrap_or(false);
    let r = crate::flush_stream_diags(cx.host, cx.fname);
    cx.hold(r);
    ok
}
