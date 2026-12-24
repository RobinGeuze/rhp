//! What the module registers: the functions and the methods' helpers of
//! mysqli.stub.php, and its constants.

use rhp_values::Value;

use super::*;
use crate::ext::mysqlnd::enum_n_def::*;

/// The functions, each under its name, with the class of the object it takes
/// first.
macro_rules! functions {
    ($m:expr; $($name:literal($($class:ident)?) => $func:path,)*) => {
        crate::register($m, &[$(($name, {
            fn f(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
                $(check_object(host, $name, args, mysqli_prop::Class::$class)?;)?
                call(host, $name, false, $func, args)
            }
            f
        })),*]);
    };
}

/// The helpers the methods of the prelude call.
macro_rules! methods {
    ($m:expr; $($helper:literal $name:literal => $func:path,)*) => {
        crate::register_helpers($m, &[$(($helper, {
            fn f(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
                call(host, $name, true, $func, args)
            }
            f
        }, 1, None)),*]);
    };
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            (
                "__mysqli_read_property",
                mysqli_prop::mysqli_read_property,
                2,
                Some(2),
            ),
            (
                "__mysqli_write_property",
                mysqli_prop::mysqli_write_property,
                3,
                Some(3),
            ),
        ],
    );
    functions! { m;
        "mysqli_affected_rows"(Link) => mysqli_api::mysqli_affected_rows,
        "mysqli_autocommit"(Link) => mysqli_api::mysqli_autocommit,
        "mysqli_begin_transaction"(Link) => mysqli_nonapi::mysqli_begin_transaction,
        "mysqli_change_user"(Link) => mysqli_api::mysqli_change_user,
        "mysqli_character_set_name"(Link) => mysqli_api::mysqli_character_set_name,
        "mysqli_close"(Link) => mysqli_api::mysqli_close,
        "mysqli_commit"(Link) => mysqli_api::mysqli_commit,
        "mysqli_connect"() => mysqli_nonapi::mysqli_connect,
        "mysqli_connect_errno"() => mysqli_nonapi::mysqli_connect_errno,
        "mysqli_connect_error"() => mysqli_nonapi::mysqli_connect_error,
        "mysqli_data_seek"(Result) => mysqli_api::mysqli_data_seek,
        "mysqli_dump_debug_info"(Link) => mysqli_api::mysqli_dump_debug_info,
        "mysqli_debug"() => mysqli_api::mysqli_debug,
        "mysqli_errno"(Link) => mysqli_api::mysqli_errno,
        "mysqli_error"(Link) => mysqli_api::mysqli_error,
        "mysqli_error_list"(Link) => mysqli_nonapi::mysqli_error_list,
        "mysqli_stmt_execute"(Stmt) => mysqli_api::mysqli_stmt_execute,
        "mysqli_execute"(Stmt) => mysqli_api::mysqli_stmt_execute,
        "mysqli_execute_query"(Link) => mysqli_api::mysqli_execute_query,
        "mysqli_fetch_field"(Result) => mysqli_api::mysqli_fetch_field,
        "mysqli_fetch_fields"(Result) => mysqli_api::mysqli_fetch_fields,
        "mysqli_fetch_field_direct"(Result) => mysqli_api::mysqli_fetch_field_direct,
        "mysqli_fetch_lengths"(Result) => mysqli_api::mysqli_fetch_lengths,
        "mysqli_fetch_all"(Result) => mysqli_nonapi::mysqli_fetch_all,
        "mysqli_fetch_array"(Result) => mysqli_nonapi::mysqli_fetch_array,
        "mysqli_fetch_assoc"(Result) => mysqli_nonapi::mysqli_fetch_assoc,
        "mysqli_fetch_object"(Result) => mysqli_nonapi::mysqli_fetch_object,
        "mysqli_fetch_row"(Result) => mysqli_api::mysqli_fetch_row,
        "mysqli_fetch_column"(Result) => mysqli_nonapi::mysqli_fetch_column,
        "mysqli_field_count"(Link) => mysqli_api::mysqli_field_count,
        "mysqli_field_seek"(Result) => mysqli_api::mysqli_field_seek,
        "mysqli_field_tell"(Result) => mysqli_api::mysqli_field_tell,
        "mysqli_free_result"(Result) => mysqli_api::mysqli_free_result,
        "mysqli_get_connection_stats"(Link) => mysqli_nonapi::mysqli_get_connection_stats,
        "mysqli_get_client_stats"() => mysqli_nonapi::mysqli_get_client_stats,
        "mysqli_get_charset"(Link) => mysqli_nonapi::mysqli_get_charset,
        "mysqli_get_client_info"(Link) => mysqli_api::mysqli_get_client_info,
        "mysqli_get_client_version"() => mysqli_api::mysqli_get_client_version,
        "mysqli_get_links_stats"() => mysqli_nonapi::mysqli_get_links_stats,
        "mysqli_get_host_info"(Link) => mysqli_api::mysqli_get_host_info,
        "mysqli_get_proto_info"(Link) => mysqli_api::mysqli_get_proto_info,
        "mysqli_get_server_info"(Link) => mysqli_api::mysqli_get_server_info,
        "mysqli_get_server_version"(Link) => mysqli_api::mysqli_get_server_version,
        "mysqli_get_warnings"(Link) => mysqli_nonapi::mysqli_get_warnings,
        "mysqli_init"() => mysqli_api::mysqli_init,
        "mysqli_info"(Link) => mysqli_api::mysqli_info,
        "mysqli_insert_id"(Link) => mysqli_api::mysqli_insert_id,
        "mysqli_kill"(Link) => mysqli_api::mysqli_kill,
        "mysqli_more_results"(Link) => mysqli_api::mysqli_more_results,
        "mysqli_multi_query"(Link) => mysqli_nonapi::mysqli_multi_query,
        "mysqli_next_result"(Link) => mysqli_api::mysqli_next_result,
        "mysqli_num_fields"(Result) => mysqli_api::mysqli_num_fields,
        "mysqli_num_rows"(Result) => mysqli_api::mysqli_num_rows,
        "mysqli_options"(Link) => mysqli_api::mysqli_options,
        "mysqli_set_opt"(Link) => mysqli_api::mysqli_options,
        "mysqli_ping"(Link) => mysqli_api::mysqli_ping,
        "mysqli_poll"() => mysqli_nonapi::mysqli_poll,
        "mysqli_prepare"(Link) => mysqli_api::mysqli_prepare,
        "mysqli_report"() => mysqli_report::mysqli_report,
        "mysqli_query"(Link) => mysqli_nonapi::mysqli_query,
        "mysqli_real_connect"(Link) => mysqli_api::mysqli_real_connect,
        "mysqli_real_escape_string"(Link) => mysqli_api::mysqli_real_escape_string,
        "mysqli_escape_string"(Link) => mysqli_api::mysqli_real_escape_string,
        "mysqli_quote_string"(Link) => mysqli_api::mysqli_quote_string,
        "mysqli_real_query"(Link) => mysqli_api::mysqli_real_query,
        "mysqli_reap_async_query"(Link) => mysqli_nonapi::mysqli_reap_async_query,
        "mysqli_release_savepoint"(Link) => mysqli_nonapi::mysqli_release_savepoint,
        "mysqli_rollback"(Link) => mysqli_api::mysqli_rollback,
        "mysqli_savepoint"(Link) => mysqli_nonapi::mysqli_savepoint,
        "mysqli_select_db"(Link) => mysqli_api::mysqli_select_db,
        "mysqli_set_charset"(Link) => mysqli_nonapi::mysqli_set_charset,
        "mysqli_stmt_affected_rows"(Stmt) => mysqli_api::mysqli_stmt_affected_rows,
        "mysqli_stmt_attr_get"(Stmt) => mysqli_api::mysqli_stmt_attr_get,
        "mysqli_stmt_attr_set"(Stmt) => mysqli_api::mysqli_stmt_attr_set,
        "mysqli_stmt_bind_param"(Stmt) => mysqli_api::mysqli_stmt_bind_param,
        "mysqli_stmt_bind_result"(Stmt) => mysqli_api::mysqli_stmt_bind_result,
        "mysqli_stmt_close"(Stmt) => mysqli_api::mysqli_stmt_close,
        "mysqli_stmt_data_seek"(Stmt) => mysqli_api::mysqli_stmt_data_seek,
        "mysqli_stmt_errno"(Stmt) => mysqli_api::mysqli_stmt_errno,
        "mysqli_stmt_error"(Stmt) => mysqli_api::mysqli_stmt_error,
        "mysqli_stmt_error_list"(Stmt) => mysqli_nonapi::mysqli_stmt_error_list,
        "mysqli_stmt_fetch"(Stmt) => mysqli_api::mysqli_stmt_fetch,
        "mysqli_stmt_field_count"(Stmt) => mysqli_api::mysqli_stmt_field_count,
        "mysqli_stmt_free_result"(Stmt) => mysqli_api::mysqli_stmt_free_result,
        "mysqli_stmt_get_result"(Stmt) => mysqli_nonapi::mysqli_stmt_get_result,
        "mysqli_stmt_get_warnings"(Stmt) => mysqli_nonapi::mysqli_stmt_get_warnings,
        "mysqli_stmt_init"(Link) => mysqli_api::mysqli_stmt_init,
        "mysqli_stmt_insert_id"(Stmt) => mysqli_api::mysqli_stmt_insert_id,
        "mysqli_stmt_more_results"(Stmt) => mysqli_api::mysqli_stmt_more_results,
        "mysqli_stmt_next_result"(Stmt) => mysqli_api::mysqli_stmt_next_result,
        "mysqli_stmt_num_rows"(Stmt) => mysqli_api::mysqli_stmt_num_rows,
        "mysqli_stmt_param_count"(Stmt) => mysqli_api::mysqli_stmt_param_count,
        "mysqli_stmt_prepare"(Stmt) => mysqli_api::mysqli_stmt_prepare,
        "mysqli_stmt_reset"(Stmt) => mysqli_api::mysqli_stmt_reset,
        "mysqli_stmt_result_metadata"(Stmt) => mysqli_api::mysqli_stmt_result_metadata,
        "mysqli_stmt_send_long_data"(Stmt) => mysqli_api::mysqli_stmt_send_long_data,
        "mysqli_stmt_store_result"(Stmt) => mysqli_api::mysqli_stmt_store_result,
        "mysqli_stmt_sqlstate"(Stmt) => mysqli_api::mysqli_stmt_sqlstate,
        "mysqli_sqlstate"(Link) => mysqli_api::mysqli_sqlstate,
        "mysqli_ssl_set"(Link) => mysqli_api::mysqli_ssl_set,
        "mysqli_stat"(Link) => mysqli_api::mysqli_stat,
        "mysqli_store_result"(Link) => mysqli_api::mysqli_store_result,
        "mysqli_thread_id"(Link) => mysqli_api::mysqli_thread_id,
        "mysqli_thread_safe"() => mysqli_api::mysqli_thread_safe,
        "mysqli_use_result"(Link) => mysqli_api::mysqli_use_result,
        "mysqli_warning_count"(Link) => mysqli_api::mysqli_warning_count,
        "mysqli_refresh"(Link) => mysqli_api::mysqli_refresh,
    }
    methods! { m;
        "__mysqli_sql_exception__getsqlstate" "mysqli_sql_exception::getSqlState" => mysqli_exception::get_sql_state,
        "__mysqli__construct" "mysqli::__construct" => mysqli_nonapi::mysqli_construct,
        "__mysqli__autocommit" "mysqli::autocommit" => mysqli_api::mysqli_autocommit,
        "__mysqli__begin_transaction" "mysqli::begin_transaction" => mysqli_nonapi::mysqli_begin_transaction,
        "__mysqli__change_user" "mysqli::change_user" => mysqli_api::mysqli_change_user,
        "__mysqli__character_set_name" "mysqli::character_set_name" => mysqli_api::mysqli_character_set_name,
        "__mysqli__close" "mysqli::close" => mysqli_api::mysqli_close,
        "__mysqli__commit" "mysqli::commit" => mysqli_api::mysqli_commit,
        "__mysqli__connect" "mysqli::connect" => mysqli_nonapi::mysqli_connect,
        "__mysqli__dump_debug_info" "mysqli::dump_debug_info" => mysqli_api::mysqli_dump_debug_info,
        "__mysqli__debug" "mysqli::debug" => mysqli_api::mysqli_debug,
        "__mysqli__get_charset" "mysqli::get_charset" => mysqli_nonapi::mysqli_get_charset,
        "__mysqli__execute_query" "mysqli::execute_query" => mysqli_api::mysqli_execute_query,
        "__mysqli__get_client_info" "mysqli::get_client_info" => mysqli_api::mysqli_get_client_info,
        "__mysqli__get_connection_stats" "mysqli::get_connection_stats" => mysqli_nonapi::mysqli_get_connection_stats,
        "__mysqli__get_server_info" "mysqli::get_server_info" => mysqli_api::mysqli_get_server_info,
        "__mysqli__get_warnings" "mysqli::get_warnings" => mysqli_nonapi::mysqli_get_warnings,
        "__mysqli__init" "mysqli::init" => mysqli_api::mysqli_init,
        "__mysqli__kill" "mysqli::kill" => mysqli_api::mysqli_kill,
        "__mysqli__multi_query" "mysqli::multi_query" => mysqli_nonapi::mysqli_multi_query,
        "__mysqli__more_results" "mysqli::more_results" => mysqli_api::mysqli_more_results,
        "__mysqli__next_result" "mysqli::next_result" => mysqli_api::mysqli_next_result,
        "__mysqli__ping" "mysqli::ping" => mysqli_api::mysqli_ping,
        "__mysqli__poll" "mysqli::poll" => mysqli_nonapi::mysqli_poll,
        "__mysqli__prepare" "mysqli::prepare" => mysqli_api::mysqli_prepare,
        "__mysqli__query" "mysqli::query" => mysqli_nonapi::mysqli_query,
        "__mysqli__real_connect" "mysqli::real_connect" => mysqli_api::mysqli_real_connect,
        "__mysqli__real_escape_string" "mysqli::real_escape_string" => mysqli_api::mysqli_real_escape_string,
        "__mysqli__quote_string" "mysqli::quote_string" => mysqli_api::mysqli_quote_string,
        "__mysqli__reap_async_query" "mysqli::reap_async_query" => mysqli_nonapi::mysqli_reap_async_query,
        "__mysqli__escape_string" "mysqli::escape_string" => mysqli_api::mysqli_real_escape_string,
        "__mysqli__real_query" "mysqli::real_query" => mysqli_api::mysqli_real_query,
        "__mysqli__release_savepoint" "mysqli::release_savepoint" => mysqli_nonapi::mysqli_release_savepoint,
        "__mysqli__rollback" "mysqli::rollback" => mysqli_api::mysqli_rollback,
        "__mysqli__savepoint" "mysqli::savepoint" => mysqli_nonapi::mysqli_savepoint,
        "__mysqli__select_db" "mysqli::select_db" => mysqli_api::mysqli_select_db,
        "__mysqli__set_charset" "mysqli::set_charset" => mysqli_nonapi::mysqli_set_charset,
        "__mysqli__options" "mysqli::options" => mysqli_api::mysqli_options,
        "__mysqli__set_opt" "mysqli::set_opt" => mysqli_api::mysqli_options,
        "__mysqli__ssl_set" "mysqli::ssl_set" => mysqli_api::mysqli_ssl_set,
        "__mysqli__stat" "mysqli::stat" => mysqli_api::mysqli_stat,
        "__mysqli__stmt_init" "mysqli::stmt_init" => mysqli_api::mysqli_stmt_init,
        "__mysqli__store_result" "mysqli::store_result" => mysqli_api::mysqli_store_result,
        "__mysqli__thread_safe" "mysqli::thread_safe" => mysqli_api::mysqli_thread_safe,
        "__mysqli__use_result" "mysqli::use_result" => mysqli_api::mysqli_use_result,
        "__mysqli__refresh" "mysqli::refresh" => mysqli_api::mysqli_refresh,
        "__mysqli_warning__construct" "mysqli_warning::__construct" => mysqli_warning::construct,
        "__mysqli_warning__next" "mysqli_warning::next" => mysqli_warning::next,
        "__mysqli_result__construct" "mysqli_result::__construct" => mysqli_result_construct,
        "__mysqli_result__close" "mysqli_result::close" => mysqli_api::mysqli_free_result,
        "__mysqli_result__free" "mysqli_result::free" => mysqli_api::mysqli_free_result,
        "__mysqli_result__data_seek" "mysqli_result::data_seek" => mysqli_api::mysqli_data_seek,
        "__mysqli_result__fetch_field" "mysqli_result::fetch_field" => mysqli_api::mysqli_fetch_field,
        "__mysqli_result__fetch_fields" "mysqli_result::fetch_fields" => mysqli_api::mysqli_fetch_fields,
        "__mysqli_result__fetch_field_direct" "mysqli_result::fetch_field_direct" => mysqli_api::mysqli_fetch_field_direct,
        "__mysqli_result__fetch_all" "mysqli_result::fetch_all" => mysqli_nonapi::mysqli_fetch_all,
        "__mysqli_result__fetch_array" "mysqli_result::fetch_array" => mysqli_nonapi::mysqli_fetch_array,
        "__mysqli_result__fetch_assoc" "mysqli_result::fetch_assoc" => mysqli_nonapi::mysqli_fetch_assoc,
        "__mysqli_result__fetch_object" "mysqli_result::fetch_object" => mysqli_nonapi::mysqli_fetch_object,
        "__mysqli_result__fetch_row" "mysqli_result::fetch_row" => mysqli_api::mysqli_fetch_row,
        "__mysqli_result__fetch_column" "mysqli_result::fetch_column" => mysqli_nonapi::mysqli_fetch_column,
        "__mysqli_result__field_seek" "mysqli_result::field_seek" => mysqli_api::mysqli_field_seek,
        "__mysqli_result__free_result" "mysqli_result::free_result" => mysqli_api::mysqli_free_result,
        "__mysqli_result__getiterator" "mysqli_result::getIterator" => mysqli_result_get_iterator,
        "__mysqli_stmt__construct" "mysqli_stmt::__construct" => mysqli_stmt_construct,
        "__mysqli_stmt__attr_get" "mysqli_stmt::attr_get" => mysqli_api::mysqli_stmt_attr_get,
        "__mysqli_stmt__attr_set" "mysqli_stmt::attr_set" => mysqli_api::mysqli_stmt_attr_set,
        "__mysqli_stmt__bind_param" "mysqli_stmt::bind_param" => mysqli_api::mysqli_stmt_bind_param,
        "__mysqli_stmt__bind_result" "mysqli_stmt::bind_result" => mysqli_api::mysqli_stmt_bind_result,
        "__mysqli_stmt__close" "mysqli_stmt::close" => mysqli_api::mysqli_stmt_close,
        "__mysqli_stmt__data_seek" "mysqli_stmt::data_seek" => mysqli_api::mysqli_stmt_data_seek,
        "__mysqli_stmt__execute" "mysqli_stmt::execute" => mysqli_api::mysqli_stmt_execute,
        "__mysqli_stmt__fetch" "mysqli_stmt::fetch" => mysqli_api::mysqli_stmt_fetch,
        "__mysqli_stmt__get_warnings" "mysqli_stmt::get_warnings" => mysqli_nonapi::mysqli_stmt_get_warnings,
        "__mysqli_stmt__result_metadata" "mysqli_stmt::result_metadata" => mysqli_api::mysqli_stmt_result_metadata,
        "__mysqli_stmt__more_results" "mysqli_stmt::more_results" => mysqli_api::mysqli_stmt_more_results,
        "__mysqli_stmt__next_result" "mysqli_stmt::next_result" => mysqli_api::mysqli_stmt_next_result,
        "__mysqli_stmt__num_rows" "mysqli_stmt::num_rows" => mysqli_api::mysqli_stmt_num_rows,
        "__mysqli_stmt__send_long_data" "mysqli_stmt::send_long_data" => mysqli_api::mysqli_stmt_send_long_data,
        "__mysqli_stmt__free_result" "mysqli_stmt::free_result" => mysqli_api::mysqli_stmt_free_result,
        "__mysqli_stmt__reset" "mysqli_stmt::reset" => mysqli_api::mysqli_stmt_reset,
        "__mysqli_stmt__prepare" "mysqli_stmt::prepare" => mysqli_api::mysqli_stmt_prepare,
        "__mysqli_stmt__store_result" "mysqli_stmt::store_result" => mysqli_api::mysqli_stmt_store_result,
        "__mysqli_stmt__get_result" "mysqli_stmt::get_result" => mysqli_nonapi::mysqli_stmt_get_result,
    }
}

pub(crate) fn constants() -> Vec<(&'static str, Value)> {
    let i = |n: i64| Value::Int(n);
    vec![
        ("MYSQLI_READ_DEFAULT_GROUP", i(MYSQL_READ_DEFAULT_GROUP)),
        ("MYSQLI_READ_DEFAULT_FILE", i(MYSQL_READ_DEFAULT_FILE)),
        ("MYSQLI_OPT_CONNECT_TIMEOUT", i(MYSQL_OPT_CONNECT_TIMEOUT)),
        ("MYSQLI_OPT_LOCAL_INFILE", i(MYSQL_OPT_LOCAL_INFILE)),
        (
            "MYSQLI_OPT_LOAD_DATA_LOCAL_DIR",
            i(MYSQL_OPT_LOAD_DATA_LOCAL_DIR),
        ),
        ("MYSQLI_INIT_COMMAND", i(MYSQL_INIT_COMMAND)),
        ("MYSQLI_OPT_READ_TIMEOUT", i(MYSQL_OPT_READ_TIMEOUT)),
        (
            "MYSQLI_OPT_NET_CMD_BUFFER_SIZE",
            i(MYSQLND_OPT_NET_CMD_BUFFER_SIZE),
        ),
        (
            "MYSQLI_OPT_NET_READ_BUFFER_SIZE",
            i(MYSQLND_OPT_NET_READ_BUFFER_SIZE),
        ),
        (
            "MYSQLI_OPT_INT_AND_FLOAT_NATIVE",
            i(MYSQLND_OPT_INT_AND_FLOAT_NATIVE),
        ),
        (
            "MYSQLI_OPT_SSL_VERIFY_SERVER_CERT",
            i(MYSQL_OPT_SSL_VERIFY_SERVER_CERT),
        ),
        ("MYSQLI_OPT_COMPRESS", i(MYSQL_OPT_COMPRESS)),
        ("MYSQLI_SERVER_PUBLIC_KEY", i(MYSQL_SERVER_PUBLIC_KEY)),
        ("MYSQLI_CLIENT_SSL", i(CLIENT_SSL.into())),
        ("MYSQLI_CLIENT_COMPRESS", i(CLIENT_COMPRESS.into())),
        ("MYSQLI_CLIENT_INTERACTIVE", i(CLIENT_INTERACTIVE.into())),
        ("MYSQLI_CLIENT_IGNORE_SPACE", i(CLIENT_IGNORE_SPACE.into())),
        ("MYSQLI_CLIENT_NO_SCHEMA", i(CLIENT_NO_SCHEMA.into())),
        ("MYSQLI_CLIENT_FOUND_ROWS", i(CLIENT_FOUND_ROWS.into())),
        (
            "MYSQLI_CLIENT_SSL_VERIFY_SERVER_CERT",
            i(CLIENT_SSL_VERIFY_SERVER_CERT.into()),
        ),
        (
            "MYSQLI_CLIENT_SSL_DONT_VERIFY_SERVER_CERT",
            i(CLIENT_SSL_DONT_VERIFY_SERVER_CERT.into()),
        ),
        (
            "MYSQLI_CLIENT_CAN_HANDLE_EXPIRED_PASSWORDS",
            i(CLIENT_CAN_HANDLE_EXPIRED_PASSWORDS.into()),
        ),
        (
            "MYSQLI_OPT_CAN_HANDLE_EXPIRED_PASSWORDS",
            i(MYSQL_OPT_CAN_HANDLE_EXPIRED_PASSWORDS),
        ),
        ("MYSQLI_STORE_RESULT", i(0)),
        ("MYSQLI_USE_RESULT", i(1)),
        ("MYSQLI_ASYNC", i(8)),
        ("MYSQLI_STORE_RESULT_COPY_DATA", i(16)),
        ("MYSQLI_ASSOC", i(1)),
        ("MYSQLI_NUM", i(2)),
        ("MYSQLI_BOTH", i(3)),
        ("MYSQLI_STMT_ATTR_UPDATE_MAX_LENGTH", i(0)),
        ("MYSQLI_STMT_ATTR_CURSOR_TYPE", i(1)),
        ("MYSQLI_CURSOR_TYPE_NO_CURSOR", i(0)),
        ("MYSQLI_CURSOR_TYPE_READ_ONLY", i(1)),
        ("MYSQLI_NOT_NULL_FLAG", i(NOT_NULL_FLAG.into())),
        ("MYSQLI_PRI_KEY_FLAG", i(PRI_KEY_FLAG.into())),
        ("MYSQLI_UNIQUE_KEY_FLAG", i(UNIQUE_KEY_FLAG.into())),
        ("MYSQLI_MULTIPLE_KEY_FLAG", i(MULTIPLE_KEY_FLAG.into())),
        ("MYSQLI_BLOB_FLAG", i(BLOB_FLAG.into())),
        ("MYSQLI_UNSIGNED_FLAG", i(UNSIGNED_FLAG.into())),
        ("MYSQLI_ZEROFILL_FLAG", i(ZEROFILL_FLAG.into())),
        ("MYSQLI_AUTO_INCREMENT_FLAG", i(AUTO_INCREMENT_FLAG.into())),
        ("MYSQLI_TIMESTAMP_FLAG", i(TIMESTAMP_FLAG.into())),
        ("MYSQLI_SET_FLAG", i(SET_FLAG.into())),
        ("MYSQLI_NUM_FLAG", i(NUM_FLAG.into())),
        ("MYSQLI_PART_KEY_FLAG", i(PART_KEY_FLAG.into())),
        ("MYSQLI_GROUP_FLAG", i(GROUP_FLAG.into())),
        ("MYSQLI_ENUM_FLAG", i(ENUM_FLAG.into())),
        ("MYSQLI_BINARY_FLAG", i(BINARY_FLAG.into())),
        (
            "MYSQLI_NO_DEFAULT_VALUE_FLAG",
            i(NO_DEFAULT_VALUE_FLAG.into()),
        ),
        ("MYSQLI_ON_UPDATE_NOW_FLAG", i(ON_UPDATE_NOW_FLAG.into())),
        ("MYSQLI_TYPE_DECIMAL", i(0)),
        ("MYSQLI_TYPE_TINY", i(1)),
        ("MYSQLI_TYPE_SHORT", i(2)),
        ("MYSQLI_TYPE_LONG", i(3)),
        ("MYSQLI_TYPE_FLOAT", i(4)),
        ("MYSQLI_TYPE_DOUBLE", i(5)),
        ("MYSQLI_TYPE_NULL", i(6)),
        ("MYSQLI_TYPE_TIMESTAMP", i(7)),
        ("MYSQLI_TYPE_LONGLONG", i(8)),
        ("MYSQLI_TYPE_INT24", i(9)),
        ("MYSQLI_TYPE_DATE", i(10)),
        ("MYSQLI_TYPE_TIME", i(11)),
        ("MYSQLI_TYPE_DATETIME", i(12)),
        ("MYSQLI_TYPE_YEAR", i(13)),
        ("MYSQLI_TYPE_NEWDATE", i(14)),
        ("MYSQLI_TYPE_ENUM", i(247)),
        ("MYSQLI_TYPE_SET", i(248)),
        ("MYSQLI_TYPE_TINY_BLOB", i(249)),
        ("MYSQLI_TYPE_MEDIUM_BLOB", i(250)),
        ("MYSQLI_TYPE_LONG_BLOB", i(251)),
        ("MYSQLI_TYPE_BLOB", i(252)),
        ("MYSQLI_TYPE_VAR_STRING", i(253)),
        ("MYSQLI_TYPE_STRING", i(254)),
        ("MYSQLI_TYPE_CHAR", i(1)),
        ("MYSQLI_TYPE_GEOMETRY", i(255)),
        ("MYSQLI_TYPE_VECTOR", i(242)),
        ("MYSQLI_TYPE_JSON", i(245)),
        ("MYSQLI_TYPE_NEWDECIMAL", i(246)),
        ("MYSQLI_TYPE_BIT", i(16)),
        ("MYSQLI_SET_CHARSET_NAME", i(MYSQL_SET_CHARSET_NAME)),
        ("MYSQLI_NO_DATA", i(100)),
        ("MYSQLI_DATA_TRUNCATED", i(101)),
        ("MYSQLI_REPORT_INDEX", i(4)),
        ("MYSQLI_REPORT_ERROR", i(1)),
        ("MYSQLI_REPORT_STRICT", i(2)),
        ("MYSQLI_REPORT_ALL", i(255)),
        ("MYSQLI_REPORT_OFF", i(0)),
        ("MYSQLI_DEBUG_TRACE_ENABLED", i(0)),
        (
            "MYSQLI_SERVER_QUERY_NO_GOOD_INDEX_USED",
            i(SERVER_QUERY_NO_GOOD_INDEX_USED.into()),
        ),
        (
            "MYSQLI_SERVER_QUERY_NO_INDEX_USED",
            i(SERVER_QUERY_NO_INDEX_USED.into()),
        ),
        (
            "MYSQLI_SERVER_QUERY_WAS_SLOW",
            i(SERVER_QUERY_WAS_SLOW.into()),
        ),
        (
            "MYSQLI_SERVER_PS_OUT_PARAMS",
            i(SERVER_PS_OUT_PARAMS.into()),
        ),
        ("MYSQLI_REFRESH_GRANT", i(1)),
        ("MYSQLI_REFRESH_LOG", i(2)),
        ("MYSQLI_REFRESH_TABLES", i(4)),
        ("MYSQLI_REFRESH_HOSTS", i(8)),
        ("MYSQLI_REFRESH_STATUS", i(16)),
        ("MYSQLI_REFRESH_THREADS", i(32)),
        ("MYSQLI_REFRESH_REPLICA", i(64)),
        ("MYSQLI_REFRESH_SLAVE", i(64)),
        ("MYSQLI_REFRESH_MASTER", i(128)),
        ("MYSQLI_REFRESH_BACKUP_LOG", i(2097152)),
        (
            "MYSQLI_TRANS_START_WITH_CONSISTENT_SNAPSHOT",
            i(TRANS_START_WITH_CONSISTENT_SNAPSHOT.into()),
        ),
        (
            "MYSQLI_TRANS_START_READ_WRITE",
            i(TRANS_START_READ_WRITE.into()),
        ),
        (
            "MYSQLI_TRANS_START_READ_ONLY",
            i(TRANS_START_READ_ONLY.into()),
        ),
        ("MYSQLI_TRANS_COR_AND_CHAIN", i(TRANS_COR_AND_CHAIN.into())),
        (
            "MYSQLI_TRANS_COR_AND_NO_CHAIN",
            i(TRANS_COR_AND_NO_CHAIN.into()),
        ),
        ("MYSQLI_TRANS_COR_RELEASE", i(TRANS_COR_RELEASE.into())),
        (
            "MYSQLI_TRANS_COR_NO_RELEASE",
            i(TRANS_COR_NO_RELEASE.into()),
        ),
        ("MYSQLI_IS_MARIADB", Value::Bool(false)),
    ]
}

/// `#[\Deprecated]` of the constants.
pub(crate) fn constant_deprecation(name: &[u8]) -> Option<String> {
    let name = std::str::from_utf8(name).ok()?;
    let (since, why) = match name {
        "MYSQLI_STORE_RESULT_COPY_DATA" => (
            "8.4",
            "as the mysqli_store_result() parameter is unused since 8.1",
        ),
        "MYSQLI_NO_DATA"
        | "MYSQLI_DATA_TRUNCATED"
        | "MYSQLI_SERVER_QUERY_NO_GOOD_INDEX_USED"
        | "MYSQLI_SERVER_QUERY_NO_INDEX_USED"
        | "MYSQLI_SERVER_QUERY_WAS_SLOW"
        | "MYSQLI_SERVER_PS_OUT_PARAMS" => ("8.1", "as it was unused"),
        "MYSQLI_REFRESH_GRANT"
        | "MYSQLI_REFRESH_LOG"
        | "MYSQLI_REFRESH_TABLES"
        | "MYSQLI_REFRESH_HOSTS"
        | "MYSQLI_REFRESH_STATUS"
        | "MYSQLI_REFRESH_THREADS"
        | "MYSQLI_REFRESH_REPLICA"
        | "MYSQLI_REFRESH_SLAVE"
        | "MYSQLI_REFRESH_MASTER"
        | "MYSQLI_REFRESH_BACKUP_LOG" => ("8.4", "as mysqli_refresh() is deprecated"),
        "MYSQLI_IS_MARIADB" => ("8.2", "as it is always false"),
        _ => return None,
    };
    Some(format!(
        "Constant {name} is deprecated since {since}, {why}"
    ))
}
