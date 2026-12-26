//! Port of mysqlnd_connection.c: the connection and what the extensions
//! call on it. A [`Mysqlnd`] is the C's `MYSQLND`, its `data` the
//! `MYSQLND_CONN_DATA` that results and statements keep alive.
//!
//! The error info has its own type in structs.rs; so does the upsert
//! status.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::{ArrayKey, PhpArray, PhpStr, Value};

use super::alloc::{self, Block, MndStr};
use super::charset::{cset_escape_quotes, cset_escape_slashes, find_charset_name, Charset};
use super::commands;
use super::enum_n_def::*;
use super::protocol_frame_codec::{Pfc, HEADER_SIZE};
use super::result::Res;
use super::statistics::{self, Stats};
use super::structs::*;
use super::tables::*;
use super::vio::{self, Vio};

/// `MYSQLND_CONN_DATA`. Every method takes `&self`: PHP code that runs in
/// the middle of an operation (an error handler) can reach the connection.
pub(crate) struct ConnData {
    pub(crate) protocol_frame_codec: RefCell<Pfc>,
    pub(crate) vio: RefCell<Vio>,
    pub(crate) scheme: RefCell<Option<MndStr>>,
    pub(crate) host_info: RefCell<Option<MndStr>>,
    pub(crate) port: Cell<u32>,
    pub(crate) thread_id: Cell<u64>,
    pub(crate) server_version: RefCell<Option<MndStr>>,
    pub(crate) protocol_version: Cell<u32>,
    pub(crate) server_capabilities: Cell<u32>,
    pub(crate) authentication_plugin_data: RefCell<Option<MndStr>>,
    pub(crate) charset: Cell<Option<&'static Charset>>,
    pub(crate) greet_charset: Cell<Option<&'static Charset>>,
    pub(crate) upsert_status: UpsertStatus,
    pub(crate) error_info: ErrorInfo,
    pub(crate) state: Cell<ConnState>,
    pub(crate) last_query_type: Cell<QueryType>,
    pub(crate) last_message: RefCell<Option<MndStr>>,
    pub(crate) field_count: Cell<u32>,
    /// A result whose header was read, before use_result() or
    /// store_result() take it.
    pub(crate) current_result: RefCell<Option<Rc<Res>>>,
    pub(crate) persistent: bool,
    pub(crate) options: RefCell<SessionOptions>,
    pub(crate) stats: Stats,
    #[allow(dead_code)] // for extensions that take a connection by the reverse API
    client_api_capabilities: Cell<u32>,
    /// The struct and its payload decoder factory.
    _blocks: [Block; 2],
}

/// `MYSQLND`.
pub(crate) struct Mysqlnd {
    pub(crate) data: Rc<ConnData>,
    _block: Block,
}

/// What `set_client_option` takes as a pointer.
#[derive(Clone, Copy, Debug)]
pub(crate) enum OptionValue<'a> {
    Int(u32),
    Str(Option<&'a [u8]>),
}

/// The arguments of `mysqlnd_connection_connect`.
#[derive(Default)]
pub(crate) struct ConnectArgs<'a> {
    pub(crate) host: Option<&'a [u8]>,
    pub(crate) user: Option<&'a [u8]>,
    pub(crate) passwd: Option<&'a [u8]>,
    pub(crate) db: Option<&'a [u8]>,
    pub(crate) port: u32,
    pub(crate) socket: Option<&'a [u8]>,
    pub(crate) mysql_flags: u32,
}

/// `mysqlnd_connection_init`.
pub(crate) fn mysqlnd_connection_init(client_flags: u32, persistent: bool) -> Mysqlnd {
    let g = super::globals();
    let _block = Block::pecalloc(alloc::SIZEOF_MYSQLND, persistent);
    let data = ConnData {
        protocol_frame_codec: RefCell::new(Pfc::new(g.net_cmd_buffer_size, persistent)),
        vio: RefCell::new(Vio::new(
            g.net_read_buffer_size,
            g.net_read_timeout,
            persistent,
        )),
        scheme: RefCell::default(),
        host_info: RefCell::default(),
        port: Cell::default(),
        thread_id: Cell::default(),
        server_version: RefCell::default(),
        protocol_version: Cell::default(),
        server_capabilities: Cell::default(),
        authentication_plugin_data: RefCell::default(),
        charset: Cell::default(),
        greet_charset: Cell::default(),
        upsert_status: UpsertStatus::default(),
        error_info: ErrorInfo::default(),
        state: Cell::new(ConnState::Alloced),
        last_query_type: Cell::new(QueryType::Upsert),
        last_message: RefCell::default(),
        field_count: Cell::default(),
        current_result: RefCell::default(),
        persistent,
        options: RefCell::default(),
        stats: Stats::new(),
        client_api_capabilities: Cell::new(client_flags),
        _blocks: [
            Block::pecalloc(alloc::SIZEOF_CONN_DATA, persistent),
            Block::pecalloc(alloc::SIZEOF_PAYLOAD_DECODER_FACTORY, persistent),
        ],
    };
    data.upsert_status.set_affected_rows_to_error();
    Mysqlnd {
        data: Rc::new(data),
        _block,
    }
}

impl Mysqlnd {
    /// `mysqlnd_connection_connect` with `mysqlnd_conn::connect`.
    pub(crate) fn connect(&self, cx: &mut Cx, args: &ConnectArgs) -> Status {
        let conn = &*self.data;
        let add = |k: &[u8], v: &[u8]| conn.set_client_option_2d(MYSQL_OPT_CONNECT_ATTR_ADD, k, v);
        add(b"_client_name", b"mysqlnd")?;
        if let Some(h) = args.host.filter(|h| !h.is_empty()) {
            add(b"_server_host", h)?;
        }
        self.data.connect(cx, args)
    }

    /// `mysqlnd_conn::close`. Results and statements that still have the
    /// connection keep its data, closed.
    pub(crate) fn close(self, cx: &mut Cx, close_type: CloseType) -> Status {
        let conn = &*self.data;
        if conn.state.get() >= ConnState::Ready {
            conn.stats.inc(match close_type {
                CloseType::Explicit => STAT_CLOSE_EXPLICIT,
                CloseType::Implicit => STAT_CLOSE_IMPLICIT,
                CloseType::Disconnected => STAT_CLOSE_DISCONNECT,
            });
        }
        let ret = conn.send_close(cx);
        ConnData::free_reference(self.data, cx);
        ret
    }
}

/// ipv6 addresses have at least two colons.
fn is_ipv6_address(s: &[u8]) -> bool {
    memchr::memchr_iter(b':', s).nth(1).is_some()
}

/// `mysqlnd_conn_data::get_scheme`: the transport, and whether it is a unix
/// socket.
fn get_scheme(hostname: &[u8], socket: Option<&[u8]>, port: u32) -> (Vec<u8>, bool) {
    if hostname.eq_ignore_ascii_case(b"localhost") {
        let socket = c_str(socket.unwrap_or(b"/tmp/mysql.sock"));
        return ([b"unix://", socket].concat(), true);
    }
    let port = if port == 0 { 3306 } else { port }.to_string();
    let port = port.as_bytes();
    let bracket = hostname.first() == Some(&b'[');
    let transport = if !bracket && is_ipv6_address(hostname) {
        [b"tcp://[", hostname, b"]:", port].concat()
    } else {
        // A host that has a port already keeps it (GH-8978).
        let has_port = if bracket {
            memchr::memchr(b']', hostname).is_some_and(|n| hostname.get(n + 1) == Some(&b':'))
        } else {
            hostname.contains(&b':')
        };
        if has_port {
            [b"tcp://", hostname].concat()
        } else {
            [b"tcp://", hostname, b":", port].concat()
        }
    };
    (transport, false)
}

impl ConnData {
    /// `mysqlnd_conn_data::free_contents`.
    fn free_contents(&self, cx: &mut Cx) {
        self.free_current_result(cx);
        self.protocol_frame_codec.borrow_mut().free_contents();
        self.vio.borrow_mut().free_contents();
        *self.scheme.borrow_mut() = None;
        *self.server_version.borrow_mut() = None;
        *self.host_info.borrow_mut() = None;
        *self.authentication_plugin_data.borrow_mut() = None;
        *self.last_message.borrow_mut() = None;
        self.charset.set(None);
        self.greet_charset.set(None);
    }

    fn free_current_result(&self, cx: &mut Cx) {
        let r = self.current_result.borrow_mut().take();
        if let Some(r) = r {
            r.free_result(cx, true);
        }
    }

    /// `mysqlnd_conn_data::set_server_option`.
    pub(crate) fn set_server_option(&self, cx: &mut Cx, option: ServerOption) -> Status {
        commands::set_option(self, cx, option)
    }

    /// `mysqlnd_conn_data::restart_psession`: a persistent connection is
    /// used again.
    pub(crate) fn restart_psession(&self) {
        self.stats.inc(STAT_CONNECT_REUSED);
        *self.current_result.borrow_mut() = None;
        *self.last_message.borrow_mut() = None;
    }

    /// `mysqlnd_conn_data::end_psession`: what the next script must not see.
    pub(crate) fn end_psession(&self, cx: &mut Cx) {
        self.free_current_result(cx);
        *self.last_message.borrow_mut() = None;
    }

    /// `mysqlnd_conn_data::execute_init_commands`.
    fn execute_init_commands(self: &Rc<Self>, cx: &mut Cx) -> Status {
        let commands: Vec<Vec<u8>> = {
            let options = self.options.borrow();
            options.init_commands.iter().map(|c| c.to_vec()).collect()
        };
        for command in commands {
            self.stats.inc(STAT_INIT_COMMAND_EXECUTED_COUNT);
            self.query(cx, &command).inspect_err(|_| {
                self.stats.inc(STAT_INIT_COMMAND_FAILED_COUNT);
            })?;
            loop {
                if self.last_query_type.get() == QueryType::Select {
                    if let Some(result) = self.use_result(cx) {
                        result.free_result(cx, true);
                    }
                }
                if self.next_result(cx).is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// `mysqlnd_conn_data::get_updated_connect_flags`.
    fn get_updated_connect_flags(&self, mysql_flags: u32) -> u32 {
        let options = self.options.borrow();
        let mut flags = mysql_flags | MYSQLND_CAPABILITIES | options.flags;
        if self.protocol_frame_codec.borrow().use_compression {
            flags |= CLIENT_COMPRESS;
        }
        let vio = self.vio.borrow();
        let o = &vio.options;
        if [
            &o.ssl_key,
            &o.ssl_cert,
            &o.ssl_ca,
            &o.ssl_capath,
            &o.ssl_cipher,
        ]
        .iter()
        .any(|v| v.is_some())
        {
            flags |= CLIENT_SSL;
        }
        if options.connect_attr.as_ref().is_some_and(|a| !a.is_empty()) {
            flags |= CLIENT_CONNECT_ATTRS;
        }
        flags
    }

    /// `mysqlnd_conn_data::connect_handshake`, with `mysqlnd_vio::connect`.
    fn connect_handshake(
        &self,
        cx: &mut Cx,
        scheme: &[u8],
        user: &[u8],
        passwd: &[u8],
        db: &[u8],
        mysql_flags: u32,
    ) -> Status {
        let timeout = {
            let mut v = self.vio.borrow_mut();
            v.close_stream();
            Vio::valid_scheme(scheme, &self.error_info)?;
            v.options.timeout_connect
        };
        let stream = vio::open_tcp_or_unix(cx, scheme, timeout, &self.error_info).ok_or(Fail)?;
        self.vio.borrow_mut().set_stream(stream, scheme);
        self.protocol_frame_codec.borrow_mut().reset();
        commands::handshake(self, cx, user, passwd, db, mysql_flags)
    }

    /// `mysqlnd_conn_data::connect`.
    fn connect(self: &Rc<Self>, cx: &mut Cx, args: &ConnectArgs) -> Status {
        self.error_info.reset();
        self.upsert_status.set_affected_rows_to_error();
        let mut reconnect = false;
        if self.state.get() > ConnState::Alloced {
            if self.state.get() < ConnState::QuitSent {
                self.stats.inc(STAT_CLOSE_IMPLICIT);
                reconnect = true;
                let _ = self.send_close(cx);
            }
            self.free_contents(cx);
            // The same handle connects again: the greeting comes without
            // compression and TLS.
            let mut pfc = self.protocol_frame_codec.borrow_mut();
            pfc.compressed = false;
            pfc.ssl = false;
        } else {
            self.set_client_option(
                MYSQLND_OPT_MAX_ALLOWED_PACKET,
                OptionValue::Int(MYSQLND_ASSEMBLED_PACKET_MAX_SIZE),
            )?;
        }
        let hostname = args
            .host
            .map(c_str)
            .filter(|h| !h.is_empty())
            .unwrap_or(b"localhost");
        let user = args.user.unwrap_or_default();
        let passwd = args.passwd.unwrap_or_default();
        let db = args
            .db
            .filter(|d| d.first().is_some_and(|c| *c != 0))
            .unwrap_or_default();
        let mut mysql_flags = args.mysql_flags;
        if !db.is_empty() {
            mysql_flags |= CLIENT_CONNECT_WITH_DB;
        }
        let (transport, unix_socket) = get_scheme(hostname, args.socket, args.port);
        mysql_flags = self.get_updated_connect_flags(mysql_flags);
        let r = self
            .connect_handshake(cx, &transport, user, passwd, db, mysql_flags)
            .and_then(|()| {
                self.state.set(ConnState::Ready);
                self.protocol_frame_codec.borrow_mut().compressed =
                    mysql_flags & CLIENT_COMPRESS != 0;
                *self.scheme.borrow_mut() =
                    Some(MndStr::pestrndup(transport.as_slice(), self.persistent));
                self.port.set(args.port);
                let host_info = if unix_socket {
                    b"Localhost via UNIX socket".to_vec()
                } else {
                    [hostname, b" via TCP/IP"].concat()
                };
                *self.host_info.borrow_mut() = Some(MndStr::pestrdup(host_info, self.persistent));
                self.error_info.reset();
                self.execute_init_commands(cx)
            });
        if r.is_err() {
            if !self.error_info.has_error() {
                self.error_info.set_client_error(
                    CR_CONNECTION_ERROR,
                    UNKNOWN_SQLSTATE,
                    [
                        b"Unknown error while trying to connect via ",
                        transport.as_slice(),
                    ]
                    .concat(),
                );
            }
            self.free_contents(cx);
            self.stats.inc(STAT_CONNECT_FAILURE);
            return Err(Fail);
        }
        self.stats.inc(STAT_CONNECT_SUCCESS);
        self.stats.inc(STAT_OPENED_CONNECTIONS);
        if reconnect {
            statistics::inc_global(STAT_RECONNECT);
        }
        if self.persistent {
            self.stats.inc(STAT_PCONNECT_SUCCESS);
            self.stats.inc(STAT_OPENED_PERSISTENT_CONNECTIONS);
        }
        Ok(())
    }

    /// `mysqlnd_conn_data::query`. PASS although the error info may have an
    /// error.
    pub(crate) fn query(&self, cx: &mut Cx, query: &[u8]) -> Status {
        self.send_query(cx, query)?;
        self.reap_query(cx)?;
        self.count_affected_rows();
        Ok(())
    }

    fn count_affected_rows(&self) {
        let n = self.upsert_status.affected_rows.get();
        if self.last_query_type.get() == QueryType::Upsert && n != 0 {
            self.stats.inc_by(STAT_ROWS_AFFECTED_NORMAL, n);
        }
    }

    /// `mysqlnd_conn_data::send_query`.
    pub(crate) fn send_query(&self, cx: &mut Cx, query: &[u8]) -> Status {
        commands::query(self, cx, query)
    }

    /// `mysqlnd_conn_data::reap_query`.
    pub(crate) fn reap_query(&self, cx: &mut Cx) -> Status {
        commands::reap_result(self, cx)
    }

    /// `mysqlnd_conn_data::ssl_set`.
    pub(crate) fn ssl_set(
        &self,
        key: Option<&[u8]>,
        cert: Option<&[u8]>,
        ca: Option<&[u8]>,
        capath: Option<&[u8]>,
        cipher: Option<&[u8]>,
    ) -> Status {
        for (option, v) in [
            (MYSQLND_OPT_SSL_KEY, key),
            (MYSQLND_OPT_SSL_CERT, cert),
            (MYSQLND_OPT_SSL_CA, ca),
            (MYSQLND_OPT_SSL_CAPATH, capath),
            (MYSQLND_OPT_SSL_CIPHER, cipher),
        ] {
            self.set_client_option(option, OptionValue::Str(v))?;
        }
        Ok(())
    }

    /// `mysqlnd_conn_data::escape_string`.
    pub(crate) fn escape_string(&self, s: &[u8]) -> Vec<u8> {
        let Some(cs) = self.charset.get().or_else(|| find_charset_name(b"latin1")) else {
            return s.to_vec();
        };
        if self.server_status() & SERVER_STATUS_NO_BACKSLASH_ESCAPES != 0 {
            cset_escape_quotes(cs, s)
        } else {
            cset_escape_slashes(cs, s)
        }
    }

    /// `mysqlnd_conn_data::dump_debug_info`.
    pub(crate) fn dump_debug_info(&self, cx: &mut Cx) -> Status {
        commands::debug(self, cx)
    }

    /// `mysqlnd_conn_data::select_db`.
    pub(crate) fn select_db(&self, cx: &mut Cx, db: &[u8]) -> Status {
        commands::init_db(self, cx, db)
    }

    /// `mysqlnd_conn_data::ping`.
    pub(crate) fn ping(&self, cx: &mut Cx) -> Status {
        commands::ping(self, cx)
    }

    /// `mysqlnd_conn_data::statistic`.
    pub(crate) fn statistic(&self, cx: &mut Cx) -> Result<Vec<u8>, Fail> {
        commands::statistics(self, cx)
    }

    /// `mysqlnd_conn_data::kill`. The server does not answer who kills
    /// itself.
    pub(crate) fn kill(&self, cx: &mut Cx, pid: u32) -> Status {
        commands::process_kill(self, cx, pid, u64::from(pid) != self.thread_id.get())
    }

    /// `mysqlnd_conn_data::set_charset`.
    pub(crate) fn set_charset(&self, cx: &mut Cx, csname: &[u8]) -> Status {
        let csname = c_str(csname);
        let Some(charset) = find_charset_name(csname) else {
            self.error_info.set_client_error(
                CR_CANT_FIND_CHARSET,
                UNKNOWN_SQLSTATE,
                "Invalid character set was provided",
            );
            return Err(Fail);
        };
        self.query(cx, &[b"SET NAMES ", csname].concat())?;
        if self.error_info.has_error() {
            return Err(Fail);
        }
        self.charset.set(Some(charset));
        Ok(())
    }

    /// `mysqlnd_conn_data::refresh`.
    pub(crate) fn refresh(&self, cx: &mut Cx, options: u8) -> Status {
        commands::refresh(self, cx, options)
    }

    /// `mysqlnd_conn_data::send_close`.
    pub(crate) fn send_close(&self, cx: &mut Cx) -> Status {
        let state = self.count_close();
        let mut ret = Ok(());
        if state == ConnState::Ready {
            if self.vio.borrow().has_valid_stream() {
                ret = commands::quit(self, cx);
                self.vio.borrow_mut().close_stream();
            }
        } else {
            // In the middle of something the connection is just cut: a
            // COM_QUIT would be taken for data.
            self.vio.borrow_mut().close_stream();
        }
        self.state.set(ConnState::QuitSent);
        ret
    }

    /// The statistics of a connection that closes.
    fn count_close(&self) -> ConnState {
        let state = self.state.get();
        if state >= ConnState::Ready {
            statistics::dec_global(STAT_OPENED_CONNECTIONS);
            if self.persistent {
                statistics::dec_global(STAT_OPENED_PERSISTENT_CONNECTIONS);
            }
        }
        if state > ConnState::Ready && state < ConnState::QuitSent {
            statistics::inc_global(STAT_CLOSE_IN_MIDDLE);
        }
        state
    }

    /// `mysqlnd_conn_data::free_reference`: the last one closes the
    /// connection.
    pub(crate) fn free_reference(conn: Rc<ConnData>, cx: &mut Cx) {
        if Rc::strong_count(&conn) == 1 {
            let _ = conn.send_close(cx);
            conn.free_contents(cx);
        }
    }

    pub(crate) fn server_status(&self) -> u32 {
        self.upsert_status.server_status.get()
    }

    /// `mysqlnd_conn_data::info`, a C string: `None` for no message.
    pub(crate) fn info(&self) -> Option<Vec<u8>> {
        let message = self.last_message.borrow();
        message
            .as_deref()
            .filter(|m| !m.is_empty())
            .map(|m| c_str(m).to_vec())
    }

    /// `mysqlnd_conn_data::charset_name`.
    pub(crate) fn charset_name(&self) -> &'static str {
        self.charset.get().map_or("", |c| c.name)
    }

    /// `mysqlnd_conn_data::get_server_version`: 80413 for 8.4.13.
    pub(crate) fn get_server_version(&self) -> u64 {
        let v = self.server_version.borrow();
        let Some(v) = v.as_ref() else { return 0 };
        let (major, v) = strtol(v);
        let (minor, v) = strtol(v.get(1..).unwrap_or_default());
        let (patch, _) = strtol(v.get(1..).unwrap_or_default());
        major
            .wrapping_mul(10000)
            .wrapping_add(minor.wrapping_mul(100).wrapping_add(patch)) as u64
    }

    /// `mysqlnd_conn_data::more_results`.
    pub(crate) fn more_results(&self) -> bool {
        self.server_status() & SERVER_MORE_RESULTS_EXISTS != 0
    }

    /// `mysqlnd_conn_data::next_result`.
    pub(crate) fn next_result(&self, cx: &mut Cx) -> Status {
        self.error_info.reset();
        if self.state.get() != ConnState::NextResultPending {
            return Err(Fail);
        }
        self.upsert_status.set_affected_rows_to_error();
        super::result::query_read_result_set_header(self, cx, None).inspect_err(|_| {
            // An error in the middle of a multi-statement cancels the rest.
            if !self.error_info.has_error() {
                cx.warn(format!("Serious error. PID={}", std::process::id()));
                self.state.set(ConnState::QuitSent);
                let _ = self.send_close(cx);
            }
        })?;
        self.count_affected_rows();
        Ok(())
    }

    /// `mysqlnd_conn_data::change_user`.
    pub(crate) fn change_user(
        &self,
        cx: &mut Cx,
        user: Option<&[u8]>,
        passwd: Option<&[u8]>,
        db: Option<&[u8]>,
        silent: bool,
    ) -> Status {
        self.error_info.reset();
        self.upsert_status.set_affected_rows_to_error();
        let plugin_data = {
            let data = self.authentication_plugin_data.borrow();
            data.as_deref().unwrap_or_default().to_vec()
        };
        let protocol = self
            .options
            .borrow()
            .auth_protocol
            .as_deref()
            .map(<[u8]>::to_vec);
        super::auth::run_authentication(
            self,
            cx,
            user.unwrap_or_default(),
            passwd.unwrap_or_default(),
            c_str(db.unwrap_or_default()),
            plugin_data,
            protocol,
            0,
            self.server_capabilities.get(),
            silent,
            true,
        )
    }

    /// `mysqlnd_conn_data::set_client_option`.
    pub(crate) fn set_client_option(&self, option: i64, value: OptionValue) -> Status {
        let int = match value {
            OptionValue::Int(n) => n,
            OptionValue::Str(_) => 0,
        };
        let string = match value {
            OptionValue::Str(s) => s.map(|s| c_str(s).to_vec()),
            OptionValue::Int(_) => None,
        };
        let pers = self.persistent;
        let dup = |s: Option<Vec<u8>>| s.map(|s| MndStr::pestrdup(s, pers));
        let flag = |options: &mut SessionOptions, flag: u32| {
            if int != 0 {
                options.flags |= flag;
            } else {
                options.flags &= !flag;
            }
        };
        let mut v = self.vio.borrow_mut();
        let mut options = self.options.borrow_mut();
        let options = &mut *options;
        match option {
            MYSQL_OPT_READ_TIMEOUT => v.options.timeout_read = int,
            MYSQL_OPT_CONNECT_TIMEOUT => v.options.timeout_connect = int,
            MYSQLND_OPT_NET_READ_BUFFER_SIZE => v.options.net_read_buffer_size = int,
            MYSQLND_OPT_SSL_KEY => v.options.ssl_key = dup(string),
            MYSQLND_OPT_SSL_CERT => v.options.ssl_cert = dup(string),
            MYSQLND_OPT_SSL_CA => v.options.ssl_ca = dup(string),
            MYSQLND_OPT_SSL_CAPATH => v.options.ssl_capath = dup(string),
            MYSQLND_OPT_SSL_CIPHER => v.options.ssl_cipher = dup(string),
            // `enum mysqlnd_ssl_peer`
            MYSQL_OPT_SSL_VERIFY_SERVER_CERT => {
                v.options.ssl_verify_peer = Some(match int {
                    1 => SslPeer::Verify,
                    2 => SslPeer::DontVerify,
                    _ => SslPeer::Default,
                })
            }
            MYSQLND_OPT_NET_CMD_BUFFER_SIZE => {
                return self
                    .protocol_frame_codec
                    .borrow_mut()
                    .set_net_cmd_buffer_size(int)
            }
            MYSQL_OPT_COMPRESS => self.protocol_frame_codec.borrow_mut().use_compression = true,
            MYSQL_SERVER_PUBLIC_KEY => {
                self.protocol_frame_codec
                    .borrow_mut()
                    .sha256_server_public_key = dup(string)
            }
            MYSQLND_OPT_INT_AND_FLOAT_NATIVE => options.int_and_float_native = int != 0,
            MYSQL_OPT_LOCAL_INFILE => flag(options, CLIENT_LOCAL_FILES),
            MYSQL_OPT_LOAD_DATA_LOCAL_DIR => {
                options.local_infile_directory = dup(string.filter(|s| !s.is_empty()))
            }
            MYSQL_INIT_COMMAND => {
                let size = (options.init_commands.len() + 1) * size_of::<usize>();
                options.init_commands_block.perealloc(size, pers);
                options.init_commands.extend(dup(string));
            }
            MYSQL_READ_DEFAULT_FILE | MYSQL_READ_DEFAULT_GROUP => {}
            MYSQL_SET_CHARSET_NAME => {
                let Some(name) = string.filter(|s| find_charset_name(s).is_some()) else {
                    self.error_info.set_client_error(
                        CR_CANT_FIND_CHARSET,
                        UNKNOWN_SQLSTATE,
                        "Unknown character set",
                    );
                    return Err(Fail);
                };
                options.charset_name = dup(Some(name));
            }
            // MYSQL_PROTOCOL_PIPE
            MYSQL_OPT_NAMED_PIPE => options.protocol = 3,
            // MYSQL_PROTOCOL_LAST
            MYSQL_OPT_PROTOCOL => {
                if int < 5 {
                    options.protocol = int;
                }
            }
            MYSQLND_OPT_MAX_ALLOWED_PACKET => {
                if int > 1 << 16 {
                    options.max_allowed_packet = int;
                }
            }
            MYSQLND_OPT_AUTH_PROTOCOL => options.auth_protocol = dup(string),
            MYSQL_OPT_CAN_HANDLE_EXPIRED_PASSWORDS => {
                flag(options, CLIENT_CAN_HANDLE_EXPIRED_PASSWORDS)
            }
            MYSQL_OPT_CONNECT_ATTR_RESET => {
                if let Some(a) = &mut options.connect_attr {
                    *a = PhpArray::new();
                }
            }
            MYSQL_OPT_CONNECT_ATTR_DELETE => {
                if let (Some(a), Some(k)) = (&mut options.connect_attr, string) {
                    a.remove(&ArrayKey::Str(PhpStr::from_vec(k)));
                }
            }
            _ => return Err(Fail),
        }
        Ok(())
    }

    /// `mysqlnd_conn_data::set_client_option_2d`.
    pub(crate) fn set_client_option_2d(&self, option: i64, key: &[u8], value: &[u8]) -> Status {
        if option != MYSQL_OPT_CONNECT_ATTR_ADD {
            return Err(Fail);
        }
        let options = &mut *self.options.borrow_mut();
        if options.connect_attr.is_none() {
            options.connect_attr_block = Block::pemalloc(alloc::SIZEOF_HASHTABLE, self.persistent);
        }
        options
            .connect_attr
            .get_or_insert_with(PhpArray::new)
            .insert(
                ArrayKey::Str(PhpStr::from_slice(c_str(key))),
                Value::str(c_str(value)),
            );
        Ok(())
    }

    /// Whether use_result() and store_result() have something to return: an
    /// upsert has nothing.
    fn fetching(&self) -> Option<Rc<Res>> {
        let result = self.current_result.borrow().clone()?;
        if self.last_query_type.get() != QueryType::Select
            || self.state.get() != ConnState::FetchingData
        {
            self.error_info.set_client_error(
                CR_COMMANDS_OUT_OF_SYNC,
                UNKNOWN_SQLSTATE,
                MYSQLND_OUT_OF_SYNC,
            );
            return None;
        }
        Some(result)
    }

    /// `mysqlnd_conn_data::use_result`.
    pub(crate) fn use_result(self: &Rc<Self>, _cx: &mut Cx) -> Option<Rc<Res>> {
        let result = self.fetching()?;
        self.stats.inc(STAT_UNBUFFERED_SETS);
        *result.conn.borrow_mut() = Some(self.clone());
        result.use_result(None);
        *self.current_result.borrow_mut() = None;
        Some(result)
    }

    /// `mysqlnd_conn_data::store_result`.
    pub(crate) fn store_result(self: &Rc<Self>, cx: &mut Cx) -> Option<Rc<Res>> {
        let result = self.fetching()?;
        self.stats.inc(STAT_BUFFERED_SETS);
        let r = result.store_result(cx, self, false);
        *self.current_result.borrow_mut() = None;
        if r.is_err() {
            result.free_result(cx, true);
            return None;
        }
        Some(result)
    }

    /// `mysqlnd_conn_data::get_connection_stats`.
    pub(crate) fn get_connection_stats(&self) -> PhpArray {
        self.stats.fill_hash()
    }

    /// `mysqlnd_conn_data::set_autocommit`.
    pub(crate) fn set_autocommit(&self, cx: &mut Cx, mode: bool) -> Status {
        self.query(
            cx,
            if mode {
                b"SET AUTOCOMMIT=1"
            } else {
                b"SET AUTOCOMMIT=0"
            },
        )
    }

    /// `mysqlnd_conn_data::tx_commit_or_rollback`.
    pub(crate) fn tx_commit_or_rollback(
        &self,
        cx: &mut Cx,
        commit: bool,
        flags: u32,
        name: Option<&[u8]>,
    ) -> Status {
        let _name = tx_name_block(name);
        let name = tx_name_comment(cx, name);
        let what: &[u8] = if commit { b"COMMIT" } else { b"ROLLBACK" };
        let options = tx_cor_options_to_string(flags);
        self.query(cx, &[what, &name, b" ", options.as_bytes()].concat())
    }

    /// `mysqlnd_conn_data::tx_begin`.
    pub(crate) fn tx_begin(&self, cx: &mut Cx, mode: u32, name: Option<&[u8]>) -> Status {
        let mut options = Vec::new();
        if mode & TRANS_START_WITH_CONSISTENT_SNAPSHOT != 0 {
            options.push("WITH CONSISTENT SNAPSHOT");
        }
        if mode & TRANS_START_READ_WRITE != 0 {
            options.push("READ WRITE");
        } else if mode & TRANS_START_READ_ONLY != 0 {
            options.push("READ ONLY");
        }
        let _name = tx_name_block(name);
        let name = tx_name_comment(cx, name);
        let query = [
            b"START TRANSACTION",
            name.as_slice(),
            b" ",
            options.join(", ").as_bytes(),
        ]
        .concat();
        let ret = self.query(cx, &query);
        // The C's test is `ret`, which FAIL is.
        if ret.is_err()
            && mode & (TRANS_START_READ_WRITE | TRANS_START_READ_ONLY) != 0
            && self.error_info.error_no.get() == 1064
        {
            self.error_info.set_client_error(CR_NOT_IMPLEMENTED, UNKNOWN_SQLSTATE,
                "This server version doesn't support 'READ WRITE' and 'READ ONLY'. Minimum 5.6.5 is required");
        }
        ret
    }

    /// `mysqlnd_conn_data::tx_savepoint`.
    pub(crate) fn tx_savepoint(&self, cx: &mut Cx, name: &[u8]) -> Status {
        self.query(cx, &[b"SAVEPOINT `", c_str(name), b"`"].concat())
    }

    /// `mysqlnd_conn_data::tx_savepoint_release`.
    pub(crate) fn tx_savepoint_release(&self, cx: &mut Cx, name: &[u8]) -> Status {
        self.query(cx, &[b"RELEASE SAVEPOINT `", c_str(name), b"`"].concat())
    }

    /// `mysqlnd_conn_data::negotiate_client_api_capabilities`.
    #[allow(dead_code)] // for extensions that take a connection by the reverse API
    pub(crate) fn negotiate_client_api_capabilities(&self, flags: u32) -> u32 {
        self.client_api_capabilities.replace(flags)
    }

    /// `pfc->send`: the payload `buffer[HEADER_SIZE..]`. A warning of OpenSSL
    /// is raised here.
    pub(crate) fn send(&self, cx: &mut Cx, buffer: &mut [u8]) -> Status {
        let sent = self.protocol_frame_codec.borrow_mut().send(
            &mut self.vio.borrow_mut(),
            buffer,
            &self.stats,
            &self.error_info,
        );
        self.raise_tls_errors(cx);
        if sent == 0 {
            return Err(Fail);
        }
        Ok(())
    }

    /// Raises what the TLS layer reported while the connection was borrowed.
    pub(crate) fn raise_tls_errors(&self, cx: &mut Cx) {
        if self.vio.borrow().has_tls_errors() {
            let r = crate::flush_stream_diags(cx.host, cx.fname);
            cx.hold(r);
        }
    }
}

/// A connection nobody closed (the engine went away before the object that
/// has it): says goodbye without a host. What php frees goes through
/// [`ConnData::free_reference`], after which this has nothing left to do.
impl Drop for ConnData {
    fn drop(&mut self) {
        if self.state.get() == ConnState::QuitSent {
            return;
        }
        let state = self.count_close();
        let vio = self.vio.get_mut();
        if state == ConnState::Ready && vio.has_valid_stream() {
            let pfc = self.protocol_frame_codec.get_mut();
            pfc.reset();
            let mut buffer = [0; HEADER_SIZE + 1];
            buffer[HEADER_SIZE] = COM_QUIT;
            pfc.send(vio, &mut buffer, &self.stats, &self.error_info);
        }
        vio.close_stream();
    }
}

/// `ZEND_STRTOL(s, &rest, 10)`: the number and what follows it, all of `s`
/// when there is none.
fn strtol(s: &[u8]) -> (i64, &[u8]) {
    let space = |c: &&u8| matches!(c, b' ' | 9..=13);
    let mut p = &s[s.iter().take_while(space).count()..];
    let negative = p.first() == Some(&b'-');
    if let Some(b'-' | b'+') = p.first() {
        p = &p[1..];
    }
    let (digits, rest) = p.split_at(p.iter().take_while(|c| c.is_ascii_digit()).count());
    if digits.is_empty() {
        return (0, s);
    }
    let add = |v: i64, c: &u8| {
        let d = i64::from(c - b'0');
        let v = v.saturating_mul(10);
        if negative {
            v.saturating_sub(d)
        } else {
            v.saturating_add(d)
        }
    };
    (digits.iter().fold(0, add), rest)
}

/// `mysqlnd_conn_data::tx_cor_options_to_string`.
fn tx_cor_options_to_string(mode: u32) -> String {
    let has = |a: u32, b: u32| mode & a != 0 && mode & b == 0;
    let mut out = Vec::new();
    if has(TRANS_COR_AND_CHAIN, TRANS_COR_AND_NO_CHAIN) {
        out.push("AND CHAIN");
    } else if has(TRANS_COR_AND_NO_CHAIN, TRANS_COR_AND_CHAIN) {
        out.push("AND NO CHAIN");
    }
    if has(TRANS_COR_RELEASE, TRANS_COR_NO_RELEASE) {
        out.push("RELEASE");
    } else if has(TRANS_COR_NO_RELEASE, TRANS_COR_RELEASE) {
        out.push("NO RELEASE");
    }
    out.join(" ")
}

/// The memory of [`tx_name_comment`].
fn tx_name_block(name: Option<&[u8]>) -> Option<Block> {
    name.map(|n| Block::emalloc(c_str(n).len() + 6))
}

/// `mysqlnd_escape_string_for_tx_name_in_comment`.
fn tx_name_comment(cx: &mut Cx, name: Option<&[u8]>) -> Vec<u8> {
    let Some(name) = name.map(c_str) else {
        return Vec::new();
    };
    let allowed = |c: &u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b' ' | b'=');
    if !name.iter().all(allowed) {
        cx.warn("Transaction name has been truncated, since it can only contain the A-Z, a-z, 0-9, \"\\\", \"-\", \"_\", and \"=\" characters");
    }
    let name: Vec<u8> = name.iter().copied().filter(|c| allowed(c)).collect();
    [b" /*", name.as_slice(), b"*/"].concat()
}

/// `mysqlnd_get_client_info`.
pub(crate) fn mysqlnd_get_client_info() -> String {
    crate::version::EXT_MYSQLND.into()
}

/// `mysqlnd_get_client_version`.
pub(crate) fn mysqlnd_get_client_version() -> i64 {
    crate::version::PHP_VERSION_ID
}

/// What [`mysqlnd_poll`] leaves in the arrays it got, as positions in them.
#[derive(Default)]
pub(crate) struct Poll {
    /// `dont_poll`: nothing was sent on them.
    pub(crate) dont_poll: Vec<usize>,
    pub(crate) read: Vec<usize>,
    pub(crate) except: Vec<usize>,
    /// How many are ready.
    pub(crate) desc_num: i64,
}

/// `mysqlnd_poll`: waits until one of the connections can be read. It is
/// `poll(2)`, but refuses the descriptors php's `select(2)` cannot take.
pub(crate) fn mysqlnd_poll(
    cx: &mut Cx,
    r_array: &[Rc<ConnData>],
    e_array: &[Rc<ConnData>],
    sec: i64,
    usec: i64,
) -> (Poll, Status) {
    let mut poll = Poll {
        read: (0..r_array.len()).collect(),
        except: (0..e_array.len()).collect(),
        ..Poll::default()
    };
    if sec < 0 || usec < 0 {
        cx.warn("Negative values passed for sec and/or usec");
        return (poll, Err(Fail));
    }
    (poll.dont_poll, poll.read) = (0..r_array.len()).partition(|&i| {
        let state = r_array[i].state.get();
        state <= ConnState::Ready || state == ConnState::QuitSent
    });
    // One entry for each descriptor: a connection may be in both arrays.
    let mut fds: Vec<libc::pollfd> = Vec::new();
    let fds_of = |fds: &mut Vec<libc::pollfd>, conns: &[Rc<ConnData>], which: &[usize], events| {
        let mut out = Vec::new();
        for &i in which {
            let Some(fd) = conns[i].vio.borrow().fd() else {
                continue;
            };
            let n = fds.iter().position(|p| p.fd == fd).unwrap_or_else(|| {
                fds.push(libc::pollfd {
                    fd,
                    events: 0,
                    revents: 0,
                });
                fds.len() - 1
            });
            fds[n].events |= events;
            out.push((i, n));
        }
        out
    };
    let which: &[usize] = &poll.read;
    let read = fds_of(&mut fds, r_array, which, libc::POLLIN);
    let which: &[usize] = &poll.except;
    let except = fds_of(&mut fds, e_array, which, libc::POLLPRI);
    if fds.is_empty() {
        cx.warn(if poll.dont_poll.is_empty() {
            "No stream arrays were passed"
        } else {
            "All arrays passed are clear"
        });
        return (poll, Err(Fail));
    }
    let max_fd = fds.iter().map(|p| p.fd).max().unwrap_or(0);
    // PHP_SAFE_MAX_FD
    if usize::try_from(max_fd).is_ok_and(|fd| fd >= libc::FD_SETSIZE) {
        cx.warn(crate::main::network::fd_setsize_message(max_fd));
        return (poll, Err(Fail));
    }
    let ms = sec
        .saturating_mul(1000)
        .saturating_add(usec.saturating_add(999) / 1000);
    if let Err(e) = crate::main::streams::plain_wrapper::poll_fds(&mut fds, ms) {
        cx.warn(format!(
            "Unable to select [{e}]: {} (max_fd={max_fd})",
            crate::main::streams::strerror(e)
        ));
        return (poll, Err(Fail));
    }
    let ready = |fds: &[libc::pollfd], of: &[(usize, usize)], events: libc::c_short| {
        of.iter()
            .filter(|(_, n)| fds[*n].revents & events != 0)
            .map(|(i, _)| *i)
            .collect::<Vec<_>>()
    };
    poll.read = ready(&fds, &read, libc::POLLIN | libc::POLLHUP | libc::POLLERR);
    // Out-of-band data only, as in an exception set: macOS reports the end
    // of a connection as POLLPRI too.
    for p in &mut fds {
        if p.revents & libc::POLLHUP != 0 {
            p.revents = 0;
        }
    }
    poll.except = ready(&fds, &except, libc::POLLPRI);
    poll.desc_num = (poll.read.len() + poll.except.len()) as i64;
    (poll, Ok(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes() {
        let s = |h: &str, sock: Option<&str>, port| {
            let (t, unix) = get_scheme(h.as_bytes(), sock.map(str::as_bytes), port);
            (String::from_utf8(t).unwrap(), unix)
        };
        assert_eq!(
            s("localhost", None, 1),
            ("unix:///tmp/mysql.sock".into(), true)
        );
        assert_eq!(s("LocalHost", Some("/a"), 1), ("unix:///a".into(), true));
        assert_eq!(s("db", None, 0), ("tcp://db:3306".into(), false));
        assert_eq!(s("db:33", None, 5), ("tcp://db:33".into(), false));
        assert_eq!(s("::1", None, 5), ("tcp://[::1]:5".into(), false));
        assert_eq!(s("[::1]", None, 5), ("tcp://[::1]:5".into(), false));
        assert_eq!(s("[::1]:7", None, 5), ("tcp://[::1]:7".into(), false));
    }

    #[test]
    fn server_versions() {
        let c = mysqlnd_connection_init(0, false);
        for (v, n) in [
            ("8.4.13", 80413),
            ("10.11.6-MariaDB-log", 101106),
            ("junk", 0),
            ("", 0),
            ("5.7", 50700),
        ] {
            *c.data.server_version.borrow_mut() = Some(MndStr::pestrdup(v, false));
            assert_eq!(c.data.get_server_version(), n, "{v}");
        }
    }

    #[test]
    fn transaction_options() {
        assert_eq!(tx_cor_options_to_string(0), "");
        assert_eq!(tx_cor_options_to_string(1 | 8), "AND CHAIN NO RELEASE");
        assert_eq!(tx_cor_options_to_string(1 | 2 | 4), "RELEASE");
    }
}
