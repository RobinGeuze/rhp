//! Port of mysqlnd_enum_n_def.h: the protocol's and the client's constants
//! and enums. The statistics are generated (tables.rs).

// sizes
pub(crate) const MYSQLND_MAX_PACKET_SIZE: usize = 256 * 256 * 256 - 1;
pub(crate) const MYSQLND_ERRMSG_SIZE: usize = 512;
pub(crate) const MYSQLND_SQLSTATE_LENGTH: usize = 5;
pub(crate) const MYSQLND_MAX_ALLOWED_USER_LEN: usize = 252;
pub(crate) const MYSQLND_MAX_ALLOWED_DB_LEN: usize = 1024;
pub(crate) const MYSQLND_NET_CMD_BUFFER_MIN_SIZE: usize = 4096;
pub(crate) const MYSQLND_STMT_ID_LENGTH: usize = 4;
pub(crate) const SCRAMBLE_LENGTH: usize = 20;
pub(crate) const SCRAMBLE_LENGTH_323: usize = 8;

pub(crate) const MYSQLND_ASSEMBLED_PACKET_MAX_SIZE: u32 = 3 * 1024 * 1024 * 1024;
pub(crate) const MYSQLND_DEFAULT_AUTH_PROTOCOL: &str = "mysql_native_password";
pub(crate) const MYSQLND_SQLSTATE_NULL: &[u8; 5] = b"00000";
pub(crate) const UNKNOWN_SQLSTATE: &[u8; 5] = b"HY000";

// the server status
pub(crate) const SERVER_STATUS_IN_TRANS: u32 = 1;
pub(crate) const SERVER_STATUS_AUTOCOMMIT: u32 = 2;
pub(crate) const SERVER_MORE_RESULTS_EXISTS: u32 = 8;
pub(crate) const SERVER_QUERY_NO_GOOD_INDEX_USED: u32 = 16;
pub(crate) const SERVER_QUERY_NO_INDEX_USED: u32 = 32;
pub(crate) const SERVER_STATUS_CURSOR_EXISTS: u32 = 64;
pub(crate) const SERVER_STATUS_LAST_ROW_SENT: u32 = 128;
pub(crate) const SERVER_STATUS_DB_DROPPED: u32 = 256;
pub(crate) const SERVER_STATUS_NO_BACKSLASH_ESCAPES: u32 = 512;
pub(crate) const SERVER_QUERY_WAS_SLOW: u32 = 2048;
pub(crate) const SERVER_PS_OUT_PARAMS: u32 = 4096;

// the capabilities
pub(crate) const CLIENT_LONG_PASSWORD: u32 = 1;
pub(crate) const CLIENT_FOUND_ROWS: u32 = 2;
pub(crate) const CLIENT_LONG_FLAG: u32 = 4;
pub(crate) const CLIENT_CONNECT_WITH_DB: u32 = 8;
pub(crate) const CLIENT_NO_SCHEMA: u32 = 16;
pub(crate) const CLIENT_COMPRESS: u32 = 32;
pub(crate) const CLIENT_ODBC: u32 = 64;
pub(crate) const CLIENT_LOCAL_FILES: u32 = 128;
pub(crate) const CLIENT_IGNORE_SPACE: u32 = 256;
pub(crate) const CLIENT_PROTOCOL_41: u32 = 512;
pub(crate) const CLIENT_INTERACTIVE: u32 = 1024;
pub(crate) const CLIENT_SSL: u32 = 2048;
pub(crate) const CLIENT_TRANSACTIONS: u32 = 8192;
pub(crate) const CLIENT_RESERVED: u32 = 16384;
pub(crate) const CLIENT_SECURE_CONNECTION: u32 = 32768;
pub(crate) const CLIENT_MULTI_STATEMENTS: u32 = 1 << 16;
pub(crate) const CLIENT_MULTI_RESULTS: u32 = 1 << 17;
pub(crate) const CLIENT_PS_MULTI_RESULTS: u32 = 1 << 18;
pub(crate) const CLIENT_PLUGIN_AUTH: u32 = 1 << 19;
pub(crate) const CLIENT_CONNECT_ATTRS: u32 = 1 << 20;
pub(crate) const CLIENT_PLUGIN_AUTH_LENENC_CLIENT_DATA: u32 = 1 << 21;
pub(crate) const CLIENT_CAN_HANDLE_EXPIRED_PASSWORDS: u32 = 1 << 22;
pub(crate) const CLIENT_SESSION_TRACK: u32 = 1 << 23;
pub(crate) const CLIENT_SSL_DONT_VERIFY_SERVER_CERT: u32 = CLIENT_ODBC;
pub(crate) const CLIENT_SSL_VERIFY_SERVER_CERT: u32 = 1 << 30;
pub(crate) const CLIENT_REMEMBER_OPTIONS: u32 = 1 << 31;

pub(crate) const MYSQLND_CAPABILITIES: u32 = CLIENT_LONG_PASSWORD
    | CLIENT_LONG_FLAG
    | CLIENT_TRANSACTIONS
    | CLIENT_PROTOCOL_41
    | CLIENT_SECURE_CONNECTION
    | CLIENT_MULTI_RESULTS
    | CLIENT_LOCAL_FILES
    | CLIENT_PLUGIN_AUTH;

// client error codes
pub(crate) const CR_UNKNOWN_ERROR: u32 = 2000;
pub(crate) const CR_CONNECTION_ERROR: u32 = 2002;
pub(crate) const CR_SERVER_GONE_ERROR: u32 = 2006;
pub(crate) const CR_OUT_OF_MEMORY: u32 = 2008;
pub(crate) const CR_SERVER_LOST: u32 = 2013;
pub(crate) const CR_COMMANDS_OUT_OF_SYNC: u32 = 2014;
pub(crate) const CR_CANT_FIND_CHARSET: u32 = 2019;
pub(crate) const CR_MALFORMED_PACKET: u32 = 2027;
pub(crate) const CR_NOT_IMPLEMENTED: u32 = 2054;
pub(crate) const CR_NO_PREPARE_STMT: u32 = 2030;
pub(crate) const CR_PARAMS_NOT_BOUND: u32 = 2031;
pub(crate) const CR_INVALID_PARAMETER_NO: u32 = 2034;
pub(crate) const CR_INVALID_BUFFER_USE: u32 = 2035;
pub(crate) const CR_LOAD_DATA_LOCAL_INFILE_REJECTED: u32 = 2068;
pub(crate) const CR_CLIENT_INTERACTION_TIMEOUT: u32 = 4031;

pub(crate) const MYSQLND_EE_FILENOTFOUND: u32 = 7890;

// transaction options
pub(crate) const TRANS_START_NO_OPT: u32 = 0;
pub(crate) const TRANS_START_WITH_CONSISTENT_SNAPSHOT: u32 = 1;
pub(crate) const TRANS_START_READ_WRITE: u32 = 2;
pub(crate) const TRANS_START_READ_ONLY: u32 = 4;
pub(crate) const TRANS_COR_NO_OPT: u32 = 0;
pub(crate) const TRANS_COR_AND_CHAIN: u32 = 1;
pub(crate) const TRANS_COR_AND_NO_CHAIN: u32 = 2;
pub(crate) const TRANS_COR_RELEASE: u32 = 4;
pub(crate) const TRANS_COR_NO_RELEASE: u32 = 8;

// COM_REFRESH
pub(crate) const MYSQLND_REFRESH_GRANT: u32 = 1;
pub(crate) const MYSQLND_REFRESH_LOG: u32 = 2;
pub(crate) const MYSQLND_REFRESH_TABLES: u32 = 4;
pub(crate) const MYSQLND_REFRESH_HOSTS: u32 = 8;
pub(crate) const MYSQLND_REFRESH_STATUS: u32 = 16;
pub(crate) const MYSQLND_REFRESH_THREADS: u32 = 32;
pub(crate) const MYSQLND_REFRESH_REPLICA: u32 = 64;
pub(crate) const MYSQLND_REFRESH_SLAVE: u32 = MYSQLND_REFRESH_REPLICA;
pub(crate) const MYSQLND_REFRESH_MASTER: u32 = 128;
pub(crate) const MYSQLND_REFRESH_BACKUP_LOG: u32 = 0x200000;

// MYSQLND_FIELD::flags
pub(crate) const NOT_NULL_FLAG: u32 = 1;
pub(crate) const PRI_KEY_FLAG: u32 = 2;
pub(crate) const UNIQUE_KEY_FLAG: u32 = 4;
pub(crate) const MULTIPLE_KEY_FLAG: u32 = 8;
pub(crate) const BLOB_FLAG: u32 = 16;
pub(crate) const UNSIGNED_FLAG: u32 = 32;
pub(crate) const ZEROFILL_FLAG: u32 = 64;
pub(crate) const BINARY_FLAG: u32 = 128;
pub(crate) const ENUM_FLAG: u32 = 256;
pub(crate) const AUTO_INCREMENT_FLAG: u32 = 512;
pub(crate) const TIMESTAMP_FLAG: u32 = 1024;
pub(crate) const SET_FLAG: u32 = 2048;
pub(crate) const NO_DEFAULT_VALUE_FLAG: u32 = 4096;
pub(crate) const ON_UPDATE_NOW_FLAG: u32 = 8192;
pub(crate) const PART_KEY_FLAG: u32 = 16384;
pub(crate) const GROUP_FLAG: u32 = 32768;
pub(crate) const NUM_FLAG: u32 = 32768;

// enum_mysqlnd_field_types
pub(crate) const MYSQL_TYPE_DECIMAL: u8 = 0;
pub(crate) const MYSQL_TYPE_TINY: u8 = 1;
pub(crate) const MYSQL_TYPE_SHORT: u8 = 2;
pub(crate) const MYSQL_TYPE_LONG: u8 = 3;
pub(crate) const MYSQL_TYPE_FLOAT: u8 = 4;
pub(crate) const MYSQL_TYPE_DOUBLE: u8 = 5;
pub(crate) const MYSQL_TYPE_NULL: u8 = 6;
pub(crate) const MYSQL_TYPE_TIMESTAMP: u8 = 7;
pub(crate) const MYSQL_TYPE_LONGLONG: u8 = 8;
pub(crate) const MYSQL_TYPE_INT24: u8 = 9;
pub(crate) const MYSQL_TYPE_DATE: u8 = 10;
pub(crate) const MYSQL_TYPE_TIME: u8 = 11;
pub(crate) const MYSQL_TYPE_DATETIME: u8 = 12;
pub(crate) const MYSQL_TYPE_YEAR: u8 = 13;
pub(crate) const MYSQL_TYPE_NEWDATE: u8 = 14;
pub(crate) const MYSQL_TYPE_VARCHAR: u8 = 15;
pub(crate) const MYSQL_TYPE_BIT: u8 = 16;
pub(crate) const MYSQL_TYPE_VECTOR: u8 = 242;
pub(crate) const MYSQL_TYPE_JSON: u8 = 245;
pub(crate) const MYSQL_TYPE_NEWDECIMAL: u8 = 246;
pub(crate) const MYSQL_TYPE_ENUM: u8 = 247;
pub(crate) const MYSQL_TYPE_SET: u8 = 248;
pub(crate) const MYSQL_TYPE_TINY_BLOB: u8 = 249;
pub(crate) const MYSQL_TYPE_MEDIUM_BLOB: u8 = 250;
pub(crate) const MYSQL_TYPE_LONG_BLOB: u8 = 251;
pub(crate) const MYSQL_TYPE_BLOB: u8 = 252;
pub(crate) const MYSQL_TYPE_VAR_STRING: u8 = 253;
pub(crate) const MYSQL_TYPE_STRING: u8 = 254;
pub(crate) const MYSQL_TYPE_GEOMETRY: u8 = 255;

// enum_mysqlnd_client_option
pub(crate) const MYSQL_OPT_CONNECT_TIMEOUT: i64 = 0;
pub(crate) const MYSQL_OPT_COMPRESS: i64 = 1;
pub(crate) const MYSQL_OPT_NAMED_PIPE: i64 = 2;
pub(crate) const MYSQL_INIT_COMMAND: i64 = 3;
pub(crate) const MYSQL_READ_DEFAULT_FILE: i64 = 4;
pub(crate) const MYSQL_READ_DEFAULT_GROUP: i64 = 5;
pub(crate) const MYSQL_SET_CHARSET_DIR: i64 = 6;
pub(crate) const MYSQL_SET_CHARSET_NAME: i64 = 7;
pub(crate) const MYSQL_OPT_LOCAL_INFILE: i64 = 8;
pub(crate) const MYSQL_OPT_PROTOCOL: i64 = 9;
pub(crate) const MYSQL_SHARED_MEMORY_BASE_NAME: i64 = 10;
pub(crate) const MYSQL_OPT_READ_TIMEOUT: i64 = 11;
pub(crate) const MYSQL_OPT_WRITE_TIMEOUT: i64 = 12;
pub(crate) const MYSQL_OPT_USE_RESULT: i64 = 13;
pub(crate) const MYSQL_OPT_USE_REMOTE_CONNECTION: i64 = 14;
pub(crate) const MYSQL_OPT_USE_EMBEDDED_CONNECTION: i64 = 15;
pub(crate) const MYSQL_OPT_GUESS_CONNECTION: i64 = 16;
pub(crate) const MYSQL_SET_CLIENT_IP: i64 = 17;
pub(crate) const MYSQL_SECURE_AUTH: i64 = 18;
pub(crate) const MYSQL_REPORT_DATA_TRUNCATION: i64 = 19;
pub(crate) const MYSQL_OPT_RECONNECT: i64 = 20;
pub(crate) const MYSQL_OPT_SSL_VERIFY_SERVER_CERT: i64 = 21;
pub(crate) const MYSQL_PLUGIN_DIR: i64 = 22;
pub(crate) const MYSQL_DEFAULT_AUTH: i64 = 23;
pub(crate) const MYSQL_OPT_BIND: i64 = 24;
pub(crate) const MYSQL_OPT_SSL_KEY: i64 = 25;
pub(crate) const MYSQL_OPT_SSL_CERT: i64 = 26;
pub(crate) const MYSQL_OPT_SSL_CA: i64 = 27;
pub(crate) const MYSQL_OPT_SSL_CAPATH: i64 = 28;
pub(crate) const MYSQL_OPT_SSL_CIPHER: i64 = 29;
pub(crate) const MYSQL_OPT_SSL_CRL: i64 = 30;
pub(crate) const MYSQL_OPT_SSL_CRLPATH: i64 = 31;
pub(crate) const MYSQL_OPT_CONNECT_ATTR_RESET: i64 = 32;
pub(crate) const MYSQL_OPT_CONNECT_ATTR_ADD: i64 = 33;
pub(crate) const MYSQL_OPT_CONNECT_ATTR_DELETE: i64 = 34;
pub(crate) const MYSQL_SERVER_PUBLIC_KEY: i64 = 35;
pub(crate) const MYSQL_ENABLE_CLEARTEXT_PLUGIN: i64 = 36;
pub(crate) const MYSQL_OPT_CAN_HANDLE_EXPIRED_PASSWORDS: i64 = 37;
pub(crate) const MYSQL_OPT_SSL_ENFORCE: i64 = 38;
pub(crate) const MYSQL_OPT_MAX_ALLOWED_PACKET: i64 = 39;
pub(crate) const MYSQL_OPT_NET_BUFFER_LENGTH: i64 = 40;
pub(crate) const MYSQL_OPT_TLS_VERSION: i64 = 41;
pub(crate) const MYSQL_OPT_SSL_MODE: i64 = 42;
pub(crate) const MYSQL_OPT_LOAD_DATA_LOCAL_DIR: i64 = 43;
pub(crate) const MYSQLND_OPT_INT_AND_FLOAT_NATIVE: i64 = 201;
pub(crate) const MYSQLND_OPT_NET_CMD_BUFFER_SIZE: i64 = 202;
pub(crate) const MYSQLND_OPT_NET_READ_BUFFER_SIZE: i64 = 203;
pub(crate) const MYSQLND_OPT_SSL_KEY: i64 = 204;
pub(crate) const MYSQLND_OPT_SSL_CERT: i64 = 205;
pub(crate) const MYSQLND_OPT_SSL_CA: i64 = 206;
pub(crate) const MYSQLND_OPT_SSL_CAPATH: i64 = 207;
pub(crate) const MYSQLND_OPT_SSL_CIPHER: i64 = 208;
pub(crate) const MYSQLND_OPT_SSL_PASSPHRASE: i64 = 209;
pub(crate) const MYSQLND_OPT_MAX_ALLOWED_PACKET: i64 = 210;
pub(crate) const MYSQLND_OPT_AUTH_PROTOCOL: i64 = 211;

// enum php_mysqlnd_server_command
pub(crate) const COM_SLEEP: u8 = 0;
pub(crate) const COM_QUIT: u8 = 1;
pub(crate) const COM_INIT_DB: u8 = 2;
pub(crate) const COM_QUERY: u8 = 3;
pub(crate) const COM_FIELD_LIST: u8 = 4;
pub(crate) const COM_CREATE_DB: u8 = 5;
pub(crate) const COM_DROP_DB: u8 = 6;
pub(crate) const COM_REFRESH: u8 = 7;
pub(crate) const COM_SHUTDOWN: u8 = 8;
pub(crate) const COM_STATISTICS: u8 = 9;
pub(crate) const COM_PROCESS_INFO: u8 = 10;
pub(crate) const COM_CONNECT: u8 = 11;
pub(crate) const COM_PROCESS_KILL: u8 = 12;
pub(crate) const COM_DEBUG: u8 = 13;
pub(crate) const COM_PING: u8 = 14;
pub(crate) const COM_TIME: u8 = 15;
pub(crate) const COM_DELAYED_INSERT: u8 = 16;
pub(crate) const COM_CHANGE_USER: u8 = 17;
pub(crate) const COM_BINLOG_DUMP: u8 = 18;
pub(crate) const COM_TABLE_DUMP: u8 = 19;
pub(crate) const COM_CONNECT_OUT: u8 = 20;
pub(crate) const COM_REGISTER_SLAVE: u8 = 21;
pub(crate) const COM_STMT_PREPARE: u8 = 22;
pub(crate) const COM_STMT_EXECUTE: u8 = 23;
pub(crate) const COM_STMT_SEND_LONG_DATA: u8 = 24;
pub(crate) const COM_STMT_CLOSE: u8 = 25;
pub(crate) const COM_STMT_RESET: u8 = 26;
pub(crate) const COM_SET_OPTION: u8 = 27;
pub(crate) const COM_STMT_FETCH: u8 = 28;
pub(crate) const COM_DAEMON: u8 = 29;
pub(crate) const COM_BINLOG_DUMP_GTID: u8 = 30;
pub(crate) const COM_RESET_CONNECTION: u8 = 31;
pub(crate) const COM_STMT_EXECUTE_BATCH: u8 = 32;

/// The names of the commands, by number.
pub(crate) const MYSQLND_COMMAND_TO_TEXT: [&str; 32] = [
    "SLEEP",
    "QUIT",
    "INIT_DB",
    "QUERY",
    "FIELD_LIST",
    "CREATE_DB",
    "DROP_DB",
    "REFRESH",
    "SHUTDOWN",
    "STATISTICS",
    "PROCESS_INFO",
    "CONNECT",
    "PROCESS_KILL",
    "DEBUG",
    "PING",
    "TIME",
    "DELAYED_INSERT",
    "CHANGE_USER",
    "BINLOG_DUMP",
    "TABLE_DUMP",
    "CONNECT_OUT",
    "REGISTER_SLAVE",
    "STMT_PREPARE",
    "STMT_EXECUTE",
    "STMT_SEND_LONG_DATA",
    "STMT_CLOSE",
    "STMT_RESET",
    "SET_OPTION",
    "STMT_FETCH",
    "DAEMON",
    "BINLOG_DUMP_GTID",
    "RESET_CONNECTION",
];

/// `IS_NUM(t)`.
pub(crate) fn is_num(t: u8) -> bool {
    t <= MYSQL_TYPE_INT24 || t == MYSQL_TYPE_YEAR || t == MYSQL_TYPE_NEWDECIMAL
}

/// `enum_func_status`'s FAIL: why is in the connection's (or statement's)
/// error info, or was raised as a warning.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Fail;

/// `enum_func_status`.
pub(crate) type Status = Result<(), Fail>;

/// `enum_mysqlnd_query_type`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum QueryType {
    Upsert,
    Select,
    LoadLocal,
}

/// `enum_mysqlnd_res_type`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ResType {
    Normal = 1,
    PsBuf,
    PsUnbuf,
}

/// `enum mysqlnd_stmt_attr`.
pub(crate) const STMT_ATTR_UPDATE_MAX_LENGTH: i64 = 0;
pub(crate) const STMT_ATTR_CURSOR_TYPE: i64 = 1;

/// `enum myslqnd_cursor_type`.
pub(crate) const CURSOR_TYPE_NO_CURSOR: i64 = 0;
pub(crate) const CURSOR_TYPE_READ_ONLY: i64 = 1;

/// `enum_mysqlnd_connection_state`, in the order the C compares them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum ConnState {
    Alloced,
    Ready,
    QuerySent,
    SendingLoadData,
    FetchingData,
    NextResultPending,
    /// The connection is "destroyed" at this stage.
    QuitSent,
}

/// `enum_connection_close_type`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CloseType {
    Explicit,
    Implicit,
    Disconnected,
}

/// `enum_mysqlnd_server_option`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ServerOption {
    MultiStatementsOn,
    MultiStatementsOff,
}

/// `enum mysqlnd_ssl_peer`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SslPeer {
    Default,
    Verify,
    DontVerify,
}

/// `enum mysqlnd_packet_type`: only what picks a packet's statistics.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PacketType {
    Greet = 0,
    AuthResp = 2,
    Ok = 4,
    Eof = 5,
    RsetHeader = 7,
    RsetFld = 8,
    Row = 9,
    Stats = 10,
    PrepareResp = 11,
    ChgUserResp = 12,
    Sha256PkRequestResponse = 14,
    CachedSha2Result = 15,
}

/// `MYSQLND_FETCH_ASSOC`, `MYSQLND_FETCH_NUM`, `MYSQLND_FETCH_BOTH`.
pub(crate) const MYSQLND_FETCH_ASSOC: u32 = 1;
pub(crate) const MYSQLND_FETCH_NUM: u32 = 2;
pub(crate) const MYSQLND_FETCH_BOTH: u32 = 1 | 2;
