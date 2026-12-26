//! Port of mysql_driver.c: the methods of a connection.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::{PhpArray, Value};

use super::mysql_statement::PdoMysqlStmt;
use super::nd;
use crate::ext::mysqlnd::connection::{
    mysqlnd_connection_init, mysqlnd_get_client_info, ConnData, ConnectArgs, Mysqlnd, OptionValue,
};
use crate::ext::mysqlnd::enum_n_def::*;
use crate::ext::mysqlnd::ps::mysqlnd_stmt_init;
use crate::ext::mysqlnd::structs::c_str;
use crate::ext::pdo::dbh::{get_bool_param, get_long_param};
use crate::ext::pdo::driver::*;
use crate::ext::pdo::pdo_sql_parser::{parse_params, pdo_mysql_scanner, Parsed, Scan};
use crate::ext::pdo::{parse_data_source, throw_exception, Cx, Dbh, Stmt};
use crate::main::ini;
use crate::Thrown;

const ATTR_USE_BUFFERED_QUERY: i64 = ATTR_DRIVER_SPECIFIC;
const ATTR_LOCAL_INFILE: i64 = ATTR_DRIVER_SPECIFIC + 1;
const ATTR_INIT_COMMAND: i64 = ATTR_DRIVER_SPECIFIC + 2;
const ATTR_COMPRESS: i64 = ATTR_DRIVER_SPECIFIC + 3;
const ATTR_FOUND_ROWS: i64 = ATTR_DRIVER_SPECIFIC + 4;
const ATTR_IGNORE_SPACE: i64 = ATTR_DRIVER_SPECIFIC + 5;
const ATTR_SSL_KEY: i64 = ATTR_DRIVER_SPECIFIC + 6;
const ATTR_SSL_CERT: i64 = ATTR_DRIVER_SPECIFIC + 7;
const ATTR_SSL_CA: i64 = ATTR_DRIVER_SPECIFIC + 8;
const ATTR_SSL_CAPATH: i64 = ATTR_DRIVER_SPECIFIC + 9;
const ATTR_SSL_CIPHER: i64 = ATTR_DRIVER_SPECIFIC + 10;
const ATTR_SERVER_PUBLIC_KEY: i64 = ATTR_DRIVER_SPECIFIC + 11;
const ATTR_MULTI_STATEMENTS: i64 = ATTR_DRIVER_SPECIFIC + 12;
const ATTR_SSL_VERIFY_SERVER_CERT: i64 = ATTR_DRIVER_SPECIFIC + 13;
const ATTR_LOCAL_INFILE_DIRECTORY: i64 = ATTR_DRIVER_SPECIFIC + 14;

/// `pdo_mysql_error_info`
#[derive(Default)]
pub(super) struct ErrorInfo {
    errcode: Cell<u32>,
    errmsg: RefCell<Vec<u8>>,
}

impl ErrorInfo {
    pub(super) fn errcode(&self) -> u32 {
        self.errcode.get()
    }

    /// `_pdo_mysql_error`: takes over the last error of `from` and returns
    /// its SQLSTATE.
    pub(super) fn set(
        &self,
        from: &crate::ext::mysqlnd::structs::ErrorInfo,
        more_results: impl FnOnce() -> bool,
    ) -> String {
        let errcode = from.error_no.get();
        self.errcode.set(errcode);
        let errmsg: Vec<u8> = match errcode {
            0 => {
                self.errmsg.borrow_mut().clear();
                return ERR_NONE.into();
            }
            2014 if more_results() => {
                b"Cannot execute queries while there are pending result sets. \
                Consider unsetting the previous PDOStatement or calling \
                PDOStatement::closeCursor()"
                    .to_vec()
            }
            2014 => b"Cannot execute queries while other unbuffered queries are active.  \
                Consider using PDOStatement::fetchAll().  Alternatively, if your code \
                is only ever going to run against mysql, you may enable query \
                buffering by setting the Pdo\\Mysql::ATTR_USE_BUFFERED_QUERY attribute."
                .to_vec(),
            2057 => b"A stored procedure returning result sets of different size was called. \
                This is not supported by libmysql"
                .to_vec(),
            _ => c_str(&from.error.borrow()).to_vec(),
        };
        *self.errmsg.borrow_mut() = errmsg;
        // (What a server sends is not ASCII for sure.)
        String::from_utf8_lossy(c_str(&from.sqlstate_or_null())).into_owned()
    }

    /// `pdo_mysql_fetch_error_func`
    fn fetch(&self, info: &mut PhpArray) {
        if self.errcode.get() != 0 {
            info.push(Value::Int(self.errcode.get().into()));
            info.push(Value::str(self.errmsg.borrow().as_slice()));
        }
    }
}

/// `pdo_mysql_db_handle`
pub(crate) struct Handle {
    /// `None` once it is closed.
    server: RefCell<Option<Mysqlnd>>,
    assume_national_character_set_strings: Cell<bool>,
    pub(super) buffered: Cell<bool>,
    emulate_prepare: Cell<bool>,
    pub(super) fetch_table_names: Cell<bool>,
    local_infile: Cell<bool>,
    einfo: ErrorInfo,
}

impl Handle {
    pub(super) fn conn(&self) -> Option<Rc<ConnData>> {
        self.server.borrow().as_ref().map(|s| s.data.clone())
    }

    /// `pdo_mysql_error(dbh)`, of a connection that is set up.
    fn error(&self, dbh: &Dbh) {
        if let Some(conn) = self.conn() {
            let state = self.einfo.set(&conn.error_info, || conn.more_results());
            dbh.set_error(&state);
        }
    }

    /// `pdo_mysql_error(dbh)` before `dbh->methods` is set: the exception,
    /// if there is an error.
    fn connect_error(&self, cx: &mut Cx, dbh: &Dbh) -> Option<Thrown> {
        self.error(dbh);
        let code = self.einfo.errcode();
        (code != 0).then(|| {
            let state = dbh.error_code.borrow().clone();
            let msg = self.einfo.errmsg.borrow().clone();
            throw_exception(cx.host, code.into(), msg, &state)
        })
    }

    /// `mysql_handle_doer`
    fn doer(&self, cx: &mut Cx, dbh: &Dbh, sql: &[u8]) -> i64 {
        let Some(conn) = self.conn() else {
            return -1;
        };
        if nd(cx, |cx| conn.query(cx, sql)).is_err() {
            self.error(dbh);
            return -1;
        }
        let c = conn.upsert_status.affected_rows.get();
        if c == u64::MAX {
            self.error(dbh);
            return if self.einfo.errcode() != 0 { -1 } else { 0 };
        }
        // MULTI_QUERY support - eat up all unfetched result sets
        if !self.eat_results(cx, &conn) {
            self.error(dbh);
            return -1;
        }
        i64::from(c as i32)
    }

    /// Reads the results nobody asked for; false when that is an error.
    pub(super) fn eat_results(&self, cx: &mut Cx, conn: &Rc<ConnData>) -> bool {
        while conn.more_results() {
            let ok = nd(cx, |cx| {
                conn.next_result(cx)?;
                if let Some(result) = conn.store_result(cx) {
                    result.free_result(cx, false);
                }
                Ok::<_, Fail>(())
            });
            if ok.is_err() {
                return false;
            }
        }
        true
    }

    /// `mysql_handle_autocommit`
    fn autocommit(&self, cx: &mut Cx, dbh: &Dbh) -> bool {
        let Some(conn) = self.conn() else {
            return false;
        };
        let mode = dbh.auto_commit.get();
        if nd(cx, |cx| conn.set_autocommit(cx, mode)).is_err() {
            self.error(dbh);
            return false;
        }
        true
    }

    fn commit_or_rollback(&self, cx: &mut Cx, dbh: &Dbh, commit: bool) -> bool {
        let Some(conn) = self.conn() else {
            return false;
        };
        if nd(cx, |cx| conn.tx_commit_or_rollback(cx, commit, 0, None)).is_err() {
            self.error(dbh);
            return false;
        }
        true
    }
}

/// The connection of `dbh`, when its driver is pdo_mysql.
pub(super) fn handle_of(dbh: &Dbh) -> Option<Rc<Handle>> {
    let drv: Rc<dyn std::any::Any> = dbh.driver()?.into_any();
    drv.downcast().ok()
}

impl DbhDriver for Handle {
    /// `mysql_handle_preparer`
    fn prepare(
        &self,
        cx: &mut Cx,
        dbh: &Dbh,
        sql: &[u8],
        stmt: &Stmt,
        _options: Option<&PhpArray>,
    ) -> bool {
        let (Some(h), Some(conn)) = (handle_of(dbh), self.conn()) else {
            return false;
        };
        let s = Rc::new(PdoMysqlStmt::new(h));
        *stmt.driver.borrow_mut() = Some(s.clone());
        stmt.supports_placeholders.set(PLACEHOLDER_NONE);
        if self.emulate_prepare.get() || conn.get_server_version() < 40100 {
            return true;
        }
        stmt.supports_placeholders.set(PLACEHOLDER_POSITIONAL);
        let parsed = match parse_params(cx, stmt, sql) {
            Ok(parsed) => parsed,
            Err(t) => {
                // Not an exception: it goes on once this returns.
                cx.pending = Some(t);
                Parsed::Failed
            }
        };
        let nsql = match parsed {
            Parsed::Same => None,
            Parsed::Rewritten(nsql) => Some(nsql),
            Parsed::Failed => {
                dbh.set_error(&stmt.error_code.borrow());
                return false;
            }
        };
        let sql = nsql.as_deref().unwrap_or(sql);
        let st = Rc::new(mysqlnd_stmt_init(&conn));
        *s.stmt.borrow_mut() = Some(st.clone());
        if nd(cx, |cx| st.prepare(cx, sql)).is_err() {
            // if the query isn't supported by the protocol, fallback to
            // emulation
            if conn.error_info.error_no.get() == 1295 {
                s.stmt.take();
                let _ = nd(cx, |cx| st.close(cx, false));
                stmt.supports_placeholders.set(PLACEHOLDER_NONE);
                return true;
            }
            self.error(dbh);
            return false;
        }
        s.num_params.set(st.data().param_count.get());
        dbh.alloc_own_columns.set(true);
        true
    }

    fn exec(&self, cx: &mut Cx, dbh: &Dbh, sql: &[u8]) -> i64 {
        self.doer(cx, dbh, sql)
    }

    /// `mysql_handle_quoter`
    fn quote(
        &self,
        _cx: &mut Cx,
        _dbh: &Dbh,
        unquoted: &[u8],
        paramtype: i64,
    ) -> Result<Option<Vec<u8>>, Thrown> {
        let Some(conn) = self.conn() else {
            return Ok(None);
        };
        let has = |flag| paramtype & flag == flag;
        let prefix: &[u8] = if has(PARAM_LOB) {
            b"_binary'"
        } else if (self.assume_national_character_set_strings.get() || has(PARAM_STR_NATL))
            && !has(PARAM_STR_CHAR)
        {
            b"N'"
        } else {
            b"'"
        };
        Ok(Some([prefix, &conn.escape_string(unquoted), b"'"].concat()))
    }

    /// `mysql_handle_begin`
    fn begin(&self, cx: &mut Cx, dbh: &Dbh) -> bool {
        self.doer(cx, dbh, b"START TRANSACTION") >= 0
    }

    /// `mysql_handle_commit`
    fn commit(&self, cx: &mut Cx, dbh: &Dbh) -> bool {
        self.commit_or_rollback(cx, dbh, true)
    }

    /// `mysql_handle_rollback`
    fn rollback(&self, cx: &mut Cx, dbh: &Dbh) -> bool {
        self.commit_or_rollback(cx, dbh, false)
    }

    /// `pdo_mysql_set_attribute`
    fn set_attribute(&self, cx: &mut Cx, dbh: &Dbh, attr: i64, v: &Value) -> Result<bool, Thrown> {
        match attr {
            ATTR_AUTOCOMMIT => {
                let bval = get_bool_param(cx, v)?;
                // ignore if the new value equals the old one
                if dbh.auto_commit.get() != bval {
                    dbh.auto_commit.set(bval);
                    return Ok(self.autocommit(cx, dbh));
                }
            }
            ATTR_DEFAULT_STR_PARAM => {
                let lval = get_long_param(cx, v)?;
                self.assume_national_character_set_strings
                    .set(lval == PARAM_STR_NATL);
            }
            ATTR_USE_BUFFERED_QUERY => self.buffered.set(get_bool_param(cx, v)?),
            ATTR_EMULATE_PREPARES => self.emulate_prepare.set(get_bool_param(cx, v)?),
            ATTR_FETCH_TABLE_NAMES => self.fetch_table_names.set(get_bool_param(cx, v)?),
            ATTR_STRINGIFY_FETCHES => {
                let native = !get_bool_param(cx, v)?;
                if let Some(conn) = self.conn() {
                    let native = OptionValue::Int(native.into());
                    // (It cannot fail.)
                    let _ = conn.set_client_option(MYSQLND_OPT_INT_AND_FLOAT_NATIVE, native);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// `pdo_mysql_last_insert_id`
    fn last_id(&self, _dbh: &Dbh, _name: Option<&[u8]>) -> Option<Vec<u8>> {
        let id = self.conn()?.upsert_status.last_insert_id.get();
        Some(id.to_string().into_bytes())
    }

    /// `pdo_mysql_fetch_error_func`
    fn fetch_err(&self, _dbh: &Dbh, stmt: Option<&Stmt>, info: &mut PhpArray) {
        let Some(stmt) = stmt else {
            return self.einfo.fetch(info);
        };
        if let Some(drv) = &*stmt.driver.borrow() {
            if let Some(s) = drv.as_any().downcast_ref::<PdoMysqlStmt>() {
                s.einfo.fetch(info);
            }
        }
    }

    /// `pdo_mysql_get_attribute`
    fn get_attribute(&self, cx: &mut Cx, dbh: &Dbh, attr: i64) -> (i32, Value) {
        let Some(conn) = self.conn() else {
            return (0, Value::Null);
        };
        let c_string = |s: Option<&[u8]>| s.map_or(Value::Null, |s| Value::str(c_str(s)));
        let v = match attr {
            ATTR_CLIENT_VERSION => Value::str(mysqlnd_get_client_info()),
            ATTR_SERVER_VERSION => c_string(conn.server_version.borrow().as_deref()),
            ATTR_CONNECTION_STATUS => c_string(conn.host_info.borrow().as_deref()),
            ATTR_SERVER_INFO => match nd(cx, |cx| conn.statistic(cx)) {
                Ok(stat) => Value::str(stat),
                Err(_) => {
                    self.error(dbh);
                    return (-1, Value::Null);
                }
            },
            ATTR_AUTOCOMMIT => Value::Bool(dbh.auto_commit.get()),
            ATTR_DEFAULT_STR_PARAM => {
                Value::Int(if self.assume_national_character_set_strings.get() {
                    PARAM_STR_NATL
                } else {
                    PARAM_STR_CHAR
                })
            }
            ATTR_USE_BUFFERED_QUERY => Value::Bool(self.buffered.get()),
            ATTR_EMULATE_PREPARES => Value::Bool(self.emulate_prepare.get()),
            ATTR_LOCAL_INFILE => Value::Bool(self.local_infile.get()),
            ATTR_LOCAL_INFILE_DIRECTORY => {
                c_string(conn.options.borrow().local_infile_directory.as_deref())
            }
            ATTR_FETCH_TABLE_NAMES => Value::Bool(self.fetch_table_names.get()),
            _ => return (0, Value::Null),
        };
        (1, v)
    }

    /// `pdo_mysql_check_liveness`
    fn check_liveness(&self, cx: &mut Cx) -> bool {
        match self.conn() {
            Some(conn) => nd(cx, |cx| conn.ping(cx)).is_ok(),
            None => false,
        }
    }

    /// `pdo_mysql_request_shutdown`
    fn persistent_shutdown(&self, cx: &mut Cx) {
        if let Some(conn) = self.conn() {
            nd(cx, |cx| conn.end_psession(cx));
        }
    }

    /// `pdo_mysql_in_transaction`
    fn in_transaction(&self, _dbh: &Dbh) -> bool {
        self.conn()
            .is_some_and(|c| c.server_status() & SERVER_STATUS_IN_TRANS != 0)
    }

    /// `mysql_handle_closer`
    fn close(&self, cx: &mut Cx) {
        let server = self.server.borrow_mut().take();
        if let Some(server) = server {
            let _ = nd(cx, |cx| server.close(cx, CloseType::Explicit));
        }
    }

    fn scanner(&self) -> Scan {
        pdo_mysql_scanner
    }

    fn into_any(self: Rc<Self>) -> Rc<dyn std::any::Any> {
        self
    }
}

/// `pdo_mysql_handle_factory`
pub(crate) fn handle_factory(
    cx: &mut Cx,
    dbh: &Dbh,
    options: Option<&PhpArray>,
) -> Result<Option<Rc<dyn DbhDriver>>, Thrown> {
    let mysql = mysqlnd_connection_init(0, dbh.is_persistent.get());
    if dbh.is_persistent.get() {
        mysql.data.restart_psession();
    }
    let h = Rc::new(Handle {
        server: RefCell::new(None),
        assume_national_character_set_strings: Cell::new(false),
        buffered: Cell::new(true),
        emulate_prepare: Cell::new(true),
        fetch_table_names: Cell::new(false),
        local_infile: Cell::new(false),
        einfo: ErrorInfo::default(),
    });
    let conn = mysql.data.clone();
    *h.server.borrow_mut() = Some(mysql);
    dbh.skip_param_evt.set(
        1 << PARAM_EVT_FREE
            | 1 << PARAM_EVT_EXEC_POST
            | 1 << PARAM_EVT_FETCH_PRE
            | 1 << PARAM_EVT_FETCH_POST
            | 1 << PARAM_EVT_NORMALIZE,
    );
    match connect(cx, dbh, options, &h, &conn) {
        Ok(true) => {}
        r => {
            // `goto cleanup`: the object's free_storage closes it.
            let error = match r {
                Err(t) => Some(t),
                Ok(_) => h.connect_error(cx, dbh),
            };
            drop(conn);
            h.close(cx);
            return error.map_or(Ok(None), Err);
        }
    }
    if !dbh.auto_commit.get() && !h.autocommit(cx, dbh) {
        // Thrown, as the methods are not set yet, and yet connected.
        if let Some(t) = h.connect_error(cx, dbh) {
            cx.set_exception(t)?;
        }
    }
    dbh.alloc_own_columns.set(true);
    Ok(Some(h))
}

/// The options and `mysqlnd_connect`. `Ok(false)` is an error of the
/// connection.
fn connect(
    cx: &mut Cx,
    dbh: &Dbh,
    options: Option<&PhpArray>,
    h: &Handle,
    conn: &Rc<ConnData>,
) -> Result<bool, Thrown> {
    let default_socket = ini::ini_value(b"pdo_mysql.default_socket").flatten();
    let mut vars = [
        (b"charset".as_slice(), None),
        (b"dbname".as_slice(), Some(Vec::new())),
        (b"host".as_slice(), Some(b"localhost".to_vec())),
        (b"port".as_slice(), Some(b"3306".to_vec())),
        (b"unix_socket".as_slice(), default_socket),
        (b"user".as_slice(), None),
        (b"password".as_slice(), None),
    ];
    parse_data_source(&dbh.data_source.borrow(), &mut vars);
    let [charset, dbname, host, port, unix_socket, user, password] = vars.map(|v| v.1);

    let set = |option, value: OptionValue| conn.set_client_option(option, value).is_ok();
    let mut connect_opts = CLIENT_MULTI_RESULTS;
    if attr_lval(options, ATTR_MULTI_STATEMENTS, 1) != 0 {
        connect_opts |= CLIENT_MULTI_STATEMENTS;
    }

    // handle MySQL options
    if options.is_some() {
        let lval = |attr, def| attr_lval(options, attr, def);
        let connect_timeout = lval(ATTR_TIMEOUT, 30);
        h.buffered.set(lval(ATTR_USE_BUFFERED_QUERY, 1) != 0);
        h.emulate_prepare.set(lval(ATTR_EMULATE_PREPARES, 1) != 0);
        h.assume_national_character_set_strings
            .set(lval(ATTR_DEFAULT_STR_PARAM, 0) == PARAM_STR_NATL);
        if lval(ATTR_FOUND_ROWS, 0) != 0 {
            connect_opts |= CLIENT_FOUND_ROWS;
        }
        if lval(ATTR_IGNORE_SPACE, 0) != 0 {
            connect_opts |= CLIENT_IGNORE_SPACE;
        }
        if !set(
            MYSQL_OPT_CONNECT_TIMEOUT,
            OptionValue::Int(connect_timeout as u32),
        ) {
            return Ok(false);
        }
        if lval(ATTR_LOCAL_INFILE, 0) != 0 {
            h.local_infile.set(true);
        }
        if let Some(dir) = attr_strval(cx, options, ATTR_LOCAL_INFILE_DIRECTORY)? {
            let dir = c_str(&dir);
            let fname = cx.fname.clone();
            // Refused, the warning is an exception (EH_THROW), and the
            // directory is not set.
            let allowed = crate::main::fopen_wrappers::check(cx.host, &fname, dir, true);
            let allowed = match allowed {
                Ok(allowed) => allowed,
                Err(t) => {
                    cx.set_exception(t)?;
                    false
                }
            };
            if allowed && !set(MYSQL_OPT_LOAD_DATA_LOCAL_DIR, OptionValue::Str(Some(dir))) {
                return Ok(false);
            }
        }
        if let Some(init_cmd) = attr_strval(cx, options, ATTR_INIT_COMMAND)? {
            if !set(MYSQL_INIT_COMMAND, OptionValue::Str(Some(&init_cmd))) {
                return Ok(false);
            }
        }
        if lval(ATTR_COMPRESS, 0) != 0 && !set(MYSQL_OPT_COMPRESS, OptionValue::Int(0)) {
            return Ok(false);
        }

        let ssl_key = attr_strval(cx, options, ATTR_SSL_KEY)?;
        let ssl_cert = attr_strval(cx, options, ATTR_SSL_CERT)?;
        let ssl_ca = attr_strval(cx, options, ATTR_SSL_CA)?;
        let ssl_capath = attr_strval(cx, options, ATTR_SSL_CAPATH)?;
        let ssl_cipher = attr_strval(cx, options, ATTR_SSL_CIPHER)?;
        let ssl = [&ssl_key, &ssl_cert, &ssl_ca, &ssl_capath, &ssl_cipher].map(|s| s.as_deref());
        if ssl.iter().any(Option::is_some) {
            let [key, cert, ca, capath, cipher] = ssl;
            let _ = conn.ssl_set(key, cert, ca, capath, cipher);
        }

        if let Some(public_key) = attr_strval(cx, options, ATTR_SERVER_PUBLIC_KEY)? {
            if !set(MYSQL_SERVER_PUBLIC_KEY, OptionValue::Str(Some(&public_key))) {
                return Ok(false);
            }
        }

        match lval(ATTR_SSL_VERIFY_SERVER_CERT, -1) {
            -1 => {}
            0 => connect_opts |= CLIENT_SSL_DONT_VERIFY_SERVER_CERT,
            _ => connect_opts |= CLIENT_SSL_VERIFY_SERVER_CERT,
        }
    }

    // Always explicitly set the LOCAL_INFILE option.
    if !set(
        MYSQL_OPT_LOCAL_INFILE,
        OptionValue::Int(h.local_infile.get().into()),
    ) {
        return Ok(false);
    }
    let stringify = attr_lval(options, ATTR_STRINGIFY_FETCHES, dbh.stringify.get().into());
    if !set(
        MYSQLND_OPT_INT_AND_FLOAT_NATIVE,
        OptionValue::Int((stringify == 0).into()),
    ) {
        return Ok(false);
    }
    if charset.is_some() && !set(MYSQL_SET_CHARSET_NAME, OptionValue::Str(charset.as_deref())) {
        return Ok(false);
    }

    let port = port.map_or(3306, |p| ini::c_atol(&p) as u32);
    let socket = unix_socket.filter(|_| host.as_deref() == Some(b"localhost"));
    if dbh.username.borrow().is_none() {
        *dbh.username.borrow_mut() = user;
    }
    if dbh.password.borrow().is_none() {
        *dbh.password.borrow_mut() = password;
    }
    let username = dbh.username.borrow().clone();
    let password = dbh.password.borrow().clone();

    let args = ConnectArgs {
        host: host.as_deref(),
        user: username.as_deref(),
        passwd: password.as_deref(),
        db: dbname.as_deref(),
        port,
        socket: socket.as_deref(),
        mysql_flags: connect_opts,
    };
    // (Nobody else has the connection yet.)
    let server = h.server.borrow_mut().take();
    let Some(server) = server else {
        return Ok(false);
    };
    let r = nd(cx, |cx| server.connect(cx, &args));
    *h.server.borrow_mut() = Some(server);
    Ok(r.is_ok())
}
