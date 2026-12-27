//! The libpq API ext/pgsql and ext/pdo_pgsql call (libpq-fe.h, libpq-fs.h),
//! and the values of its enums.

#![allow(non_snake_case)]

use std::ffi::{c_char, c_int, c_uchar, c_void, CStr};
use std::sync::OnceLock;

/// `PGconn`, opaque.
#[repr(C)]
pub struct PGconn {
    _p: [u8; 0],
}
/// `PGresult`, opaque.
#[repr(C)]
pub struct PGresult {
    _p: [u8; 0],
}
/// `PGcancel`, opaque.
#[repr(C)]
pub struct PGcancel {
    _p: [u8; 0],
}

/// `PGnotify`
#[repr(C)]
pub struct PGnotify {
    pub relname: *mut c_char,
    pub be_pid: c_int,
    pub extra: *mut c_char,
    next: *mut PGnotify,
}

pub type Oid = u32;
pub type NoticeProcessor = unsafe extern "C" fn(*mut c_void, *const c_char);

/// `ConnStatusType`
pub const CONNECTION_OK: c_int = 0;
pub const CONNECTION_BAD: c_int = 1;
pub const CONNECTION_STARTED: c_int = 2;
pub const CONNECTION_MADE: c_int = 3;
pub const CONNECTION_AWAITING_RESPONSE: c_int = 4;
pub const CONNECTION_AUTH_OK: c_int = 5;
pub const CONNECTION_SETENV: c_int = 6;
pub const CONNECTION_SSL_STARTUP: c_int = 7;
pub const CONNECTION_CONSUME: c_int = 9;

/// `ExecStatusType`
pub const PGRES_EMPTY_QUERY: c_int = 0;
pub const PGRES_COMMAND_OK: c_int = 1;
pub const PGRES_TUPLES_OK: c_int = 2;
pub const PGRES_COPY_OUT: c_int = 3;
pub const PGRES_COPY_IN: c_int = 4;
pub const PGRES_BAD_RESPONSE: c_int = 5;
pub const PGRES_NONFATAL_ERROR: c_int = 6;
pub const PGRES_FATAL_ERROR: c_int = 7;
pub const PGRES_COPY_BOTH: c_int = 8;
pub const PGRES_SINGLE_TUPLE: c_int = 9;
pub const PGRES_TUPLES_CHUNK: c_int = 12;

/// `PGTransactionStatusType`
pub const PQTRANS_IDLE: c_int = 0;

pub const PG_DIAG_SQLSTATE: c_int = b'C' as c_int;

pub const INV_WRITE: c_int = 0x0002_0000;
pub const INV_READ: c_int = 0x0004_0000;

/// `pgsql_libpq_version`: the version of the libpq rhp was built against,
/// which is the one it loads ([`LIBPQ`]).
pub fn version() -> String {
    let n: c_int = env!("RHP_PG_VERSION_NUM").parse().unwrap_or(0);
    version_string(n)
}

/// `php_libpq_version`
pub fn version_string(version: c_int) -> String {
    let major = version / 10000;
    if major >= 10 {
        return format!("{major}.{}", version % 10000);
    }
    format!("{major}.{}.{}", version / 100 % 100, version % 100)
}

/// The libpq build.rs found, opened with dlopen at the first connection: it
/// brings an OpenSSL and a Kerberos of its own, which no other script has
/// to load (docs/design/libraries.md).
const LIBPQ: &str = concat!(env!("RHP_LIBPQ_DLOPEN"), "\0");

fn handle() -> &'static Result<usize, String> {
    static HANDLE: OnceLock<Result<usize, String>> = OnceLock::new();
    HANDLE.get_or_init(|| unsafe {
        let flags = libc::RTLD_NOW | libc::RTLD_LOCAL;
        // An ELF binary exports the functions of its static OpenSSL that its
        // shared libraries name, and libpq would bind to those before its
        // own OpenSSL's: two releases mixed in one connection.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let flags = flags | libc::RTLD_DEEPBIND;
        let h = libc::dlopen(LIBPQ.as_ptr().cast(), flags);
        if h.is_null() {
            let err = CStr::from_ptr(libc::dlerror()).to_string_lossy();
            return Err(format!("cannot load libpq: {err}"));
        }
        Ok(h as usize)
    })
}

/// Opens libpq (once) and looks its functions up. The error is dlerror's
/// text or the missing symbol.
pub fn open() -> Result<(), String> {
    api().as_ref().map(|_| ()).map_err(String::clone)
}

unsafe fn lookup(h: usize, name: &CStr) -> Result<*mut c_void, String> {
    let p = unsafe { libc::dlsym(h as *mut c_void, name.as_ptr()) };
    if p.is_null() {
        return Err(format!("libpq has no {}", name.to_string_lossy()));
    }
    Ok(p)
}

/// Declares libpq functions: each is a wrapper with the C signature that
/// calls through a table looked up once.
macro_rules! libpq {
    ($(pub fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)?;)*) => {
        struct Api {
            $($name: unsafe extern "C" fn($($ty),*) $(-> $ret)?,)*
        }

        fn api() -> &'static Result<Api, String> {
            static API: OnceLock<Result<Api, String>> = OnceLock::new();
            API.get_or_init(|| {
                let h = handle().clone()?;
                unsafe {
                    Ok(Api {
                        $($name: std::mem::transmute::<
                            *mut c_void,
                            unsafe extern "C" fn($($ty),*) $(-> $ret)?,
                        >(lookup(h, CStr::from_bytes_with_nul(
                            concat!(stringify!($name), "\0").as_bytes(),
                        ).unwrap())?),)*
                    })
                }
            })
        }

        $(
            #[allow(clippy::too_many_arguments, clippy::missing_safety_doc)]
            pub unsafe fn $name($($arg: $ty),*) $(-> $ret)? {
                // (Every connection starts with `open`, and there is no
                // result without a connection.)
                let api = match api() {
                    Ok(api) => api,
                    Err(e) => {
                        eprintln!("rhp: {e}");
                        std::process::exit(1);
                    }
                };
                unsafe { (api.$name)($($arg),*) }
            }
        )*
    };
}

type Conn = *mut PGconn;
type Res = *mut PGresult;
type Str = *const c_char;

libpq! {
    pub fn PQconnectdb(conninfo: Str) -> Conn;
    pub fn PQconnectStart(conninfo: Str) -> Conn;
    pub fn PQconnectPoll(conn: Conn) -> c_int;
    pub fn PQfinish(conn: Conn);
    pub fn PQreset(conn: Conn);
    pub fn PQstatus(conn: Conn) -> c_int;
    pub fn PQtransactionStatus(conn: Conn) -> c_int;
    pub fn PQparameterStatus(conn: Conn, name: Str) -> Str;
    pub fn PQprotocolVersion(conn: Conn) -> c_int;
    pub fn PQlibVersion() -> c_int;
    pub fn PQerrorMessage(conn: Conn) -> Str;
    pub fn PQsocket(conn: Conn) -> c_int;
    pub fn PQbackendPID(conn: Conn) -> c_int;
    pub fn PQdb(conn: Conn) -> Str;
    pub fn PQhost(conn: Conn) -> Str;
    pub fn PQport(conn: Conn) -> Str;
    pub fn PQtty(conn: Conn) -> Str;
    pub fn PQoptions(conn: Conn) -> Str;
    pub fn PQclientEncoding(conn: Conn) -> c_int;
    pub fn PQsetClientEncoding(conn: Conn, encoding: Str) -> c_int;
    pub fn pg_encoding_to_char(encoding: c_int) -> Str;
    pub fn PQsetErrorVerbosity(conn: Conn, verbosity: c_int) -> c_int;
    pub fn PQsetErrorContextVisibility(conn: Conn, show: c_int) -> c_int;
    pub fn PQsetNoticeProcessor(
        conn: Conn,
        proc: Option<NoticeProcessor>,
        arg: *mut c_void,
    ) -> Option<NoticeProcessor>;
    pub fn PQtrace(conn: Conn, debug_port: *mut libc::FILE);
    pub fn PQsetTraceFlags(conn: Conn, flags: c_int);
    pub fn PQuntrace(conn: Conn);
    pub fn PQgetCancel(conn: Conn) -> *mut PGcancel;
    pub fn PQfreeCancel(cancel: *mut PGcancel);
    pub fn PQcancel(cancel: *mut PGcancel, errbuf: *mut c_char, size: c_int) -> c_int;
    pub fn PQchangePassword(conn: Conn, user: Str, passwd: Str) -> Res;

    pub fn PQexec(conn: Conn, query: Str) -> Res;
    pub fn PQexecParams(
        conn: Conn,
        command: Str,
        n_params: c_int,
        types: *const Oid,
        values: *const Str,
        lengths: *const c_int,
        formats: *const c_int,
        result_format: c_int,
    ) -> Res;
    pub fn PQprepare(
        conn: Conn,
        name: Str,
        query: Str,
        n_params: c_int,
        types: *const Oid,
    ) -> Res;
    pub fn PQexecPrepared(
        conn: Conn,
        name: Str,
        n_params: c_int,
        values: *const Str,
        lengths: *const c_int,
        formats: *const c_int,
        result_format: c_int,
    ) -> Res;
    pub fn PQclosePrepared(conn: Conn, name: Str) -> Res;
    pub fn PQclosePortal(conn: Conn, name: Str) -> Res;
    pub fn PQsendQuery(conn: Conn, query: Str) -> c_int;
    pub fn PQsendQueryParams(
        conn: Conn,
        command: Str,
        n_params: c_int,
        types: *const Oid,
        values: *const Str,
        lengths: *const c_int,
        formats: *const c_int,
        result_format: c_int,
    ) -> c_int;
    pub fn PQsendPrepare(
        conn: Conn,
        name: Str,
        query: Str,
        n_params: c_int,
        types: *const Oid,
    ) -> c_int;
    pub fn PQsendQueryPrepared(
        conn: Conn,
        name: Str,
        n_params: c_int,
        values: *const Str,
        lengths: *const c_int,
        formats: *const c_int,
        result_format: c_int,
    ) -> c_int;
    pub fn PQsetSingleRowMode(conn: Conn) -> c_int;
    pub fn PQsetChunkedRowsMode(conn: Conn, size: c_int) -> c_int;
    pub fn PQgetResult(conn: Conn) -> Res;
    pub fn PQisBusy(conn: Conn) -> c_int;
    pub fn PQconsumeInput(conn: Conn) -> c_int;
    pub fn PQnotifies(conn: Conn) -> *mut PGnotify;
    pub fn PQsetnonblocking(conn: Conn, arg: c_int) -> c_int;
    pub fn PQisnonblocking(conn: Conn) -> c_int;
    pub fn PQflush(conn: Conn) -> c_int;
    pub fn PQsocketPoll(sock: c_int, read: c_int, write: c_int, end_time: i64) -> c_int;
    pub fn PQputCopyData(conn: Conn, buffer: Str, n: c_int) -> c_int;
    pub fn PQputCopyEnd(conn: Conn, errormsg: Str) -> c_int;
    pub fn PQgetCopyData(conn: Conn, buffer: *mut *mut c_char, is_async: c_int) -> c_int;
    pub fn PQputline(conn: Conn, s: Str) -> c_int;
    pub fn PQendcopy(conn: Conn) -> c_int;

    pub fn PQclear(res: Res);
    pub fn PQresultStatus(res: Res) -> c_int;
    pub fn PQresultErrorMessage(res: Res) -> Str;
    pub fn PQresultErrorField(res: Res, code: c_int) -> Str;
    pub fn PQresultMemorySize(res: Res) -> usize;
    pub fn PQntuples(res: Res) -> c_int;
    pub fn PQnfields(res: Res) -> c_int;
    pub fn PQfname(res: Res, field: c_int) -> Str;
    pub fn PQfnumber(res: Res, name: Str) -> c_int;
    pub fn PQftable(res: Res, field: c_int) -> Oid;
    pub fn PQftype(res: Res, field: c_int) -> Oid;
    pub fn PQfsize(res: Res, field: c_int) -> c_int;
    pub fn PQfmod(res: Res, field: c_int) -> c_int;
    pub fn PQcmdStatus(res: Res) -> Str;
    pub fn PQcmdTuples(res: Res) -> Str;
    pub fn PQoidValue(res: Res) -> Oid;
    pub fn PQgetvalue(res: Res, row: c_int, field: c_int) -> *const c_uchar;
    pub fn PQgetlength(res: Res, row: c_int, field: c_int) -> c_int;
    pub fn PQgetisnull(res: Res, row: c_int, field: c_int) -> c_int;

    pub fn PQfreemem(p: *mut c_void);
    pub fn PQescapeStringConn(
        conn: Conn,
        to: *mut c_char,
        from: Str,
        length: usize,
        error: *mut c_int,
    ) -> usize;
    pub fn PQescapeString(to: *mut c_char, from: Str, length: usize) -> usize;
    pub fn PQescapeByteaConn(
        conn: Conn,
        from: *const c_uchar,
        length: usize,
        to_length: *mut usize,
    ) -> *mut c_uchar;
    pub fn PQescapeBytea(
        from: *const c_uchar,
        length: usize,
        to_length: *mut usize,
    ) -> *mut c_uchar;
    pub fn PQunescapeBytea(s: *const c_uchar, length: *mut usize) -> *mut c_uchar;
    pub fn PQescapeLiteral(conn: Conn, s: Str, length: usize) -> *mut c_char;
    pub fn PQescapeIdentifier(conn: Conn, s: Str, length: usize) -> *mut c_char;

    pub fn lo_open(conn: Conn, oid: Oid, mode: c_int) -> c_int;
    pub fn lo_close(conn: Conn, fd: c_int) -> c_int;
    pub fn lo_read(conn: Conn, fd: c_int, buf: *mut c_char, len: usize) -> c_int;
    pub fn lo_write(conn: Conn, fd: c_int, buf: Str, len: usize) -> c_int;
    pub fn lo_lseek64(conn: Conn, fd: c_int, offset: i64, whence: c_int) -> i64;
    pub fn lo_tell64(conn: Conn, fd: c_int) -> i64;
    pub fn lo_truncate64(conn: Conn, fd: c_int, len: i64) -> c_int;
    pub fn lo_creat(conn: Conn, mode: c_int) -> Oid;
    pub fn lo_create(conn: Conn, oid: Oid) -> Oid;
    pub fn lo_unlink(conn: Conn, oid: Oid) -> c_int;
    pub fn lo_import(conn: Conn, filename: Str) -> Oid;
    pub fn lo_import_with_oid(conn: Conn, filename: Str, oid: Oid) -> Oid;
    pub fn lo_export(conn: Conn, oid: Oid, filename: Str) -> c_int;
}
