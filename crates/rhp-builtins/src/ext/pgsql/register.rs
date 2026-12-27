//! What the module registers: the functions of pgsql.stub.php, each alias
//! under its own name (which the messages show), and the constants.

use rhp_values::Value;

use super::connection as c;
use super::convert as v;
use super::lob as l;
use super::result as r;
use super::*;

macro_rules! functions {
    ($m:expr; $($name:literal => $func:path,)*) => {
        crate::register($m, &[$(($name, {
            fn f(host: &mut dyn Host, args: &[Value]) -> R {
                call(host, $name, $func, args)
            }
            f
        })),*]);
    };
}

pub(crate) fn register(m: &mut crate::Registry) {
    functions! { m;
        "pg_connect" => c::pg_connect,
        "pg_pconnect" => c::pg_pconnect,
        "pg_connect_poll" => c::pg_connect_poll,
        "pg_close" => c::pg_close,
        "pg_dbname" => c::pg_dbname,
        "pg_last_error" => c::pg_last_error,
        "pg_errormessage" => c::pg_last_error,
        "pg_options" => c::pg_options,
        "pg_port" => c::pg_port,
        "pg_tty" => c::pg_tty,
        "pg_host" => c::pg_host,
        "pg_version" => c::pg_version,
        "pg_jit" => c::pg_jit,
        "pg_parameter_status" => c::pg_parameter_status,
        "pg_ping" => c::pg_ping,
        "pg_query" => c::pg_query,
        "pg_exec" => c::pg_query,
        "pg_query_params" => c::pg_query_params,
        "pg_prepare" => c::pg_prepare,
        "pg_execute" => c::pg_execute,
        "pg_num_rows" => r::pg_num_rows,
        "pg_numrows" => r::pg_num_rows,
        "pg_num_fields" => r::pg_num_fields,
        "pg_numfields" => r::pg_num_fields,
        "pg_affected_rows" => r::pg_affected_rows,
        "pg_cmdtuples" => r::pg_affected_rows,
        "pg_last_notice" => c::pg_last_notice,
        "pg_field_table" => r::pg_field_table,
        "pg_field_name" => r::pg_field_name,
        "pg_fieldname" => r::pg_field_name,
        "pg_field_size" => r::pg_field_size,
        "pg_fieldsize" => r::pg_field_size,
        "pg_field_type" => r::pg_field_type,
        "pg_fieldtype" => r::pg_field_type,
        "pg_field_type_oid" => r::pg_field_type_oid,
        "pg_field_num" => r::pg_field_num,
        "pg_fieldnum" => r::pg_field_num,
        "pg_fetch_result" => r::pg_fetch_result,
        "pg_result" => r::pg_fetch_result,
        "pg_fetch_row" => r::pg_fetch_row,
        "pg_fetch_assoc" => r::pg_fetch_assoc,
        "pg_fetch_array" => r::pg_fetch_array,
        "pg_fetch_object" => r::pg_fetch_object,
        "pg_fetch_all" => r::pg_fetch_all,
        "pg_fetch_all_columns" => r::pg_fetch_all_columns,
        "pg_result_seek" => r::pg_result_seek,
        "pg_field_prtlen" => r::pg_field_prtlen,
        "pg_fieldprtlen" => r::pg_fieldprtlen,
        "pg_field_is_null" => r::pg_field_is_null,
        "pg_fieldisnull" => r::pg_fieldisnull,
        "pg_free_result" => r::pg_free_result,
        "pg_freeresult" => r::pg_free_result,
        "pg_last_oid" => r::pg_last_oid,
        "pg_getlastoid" => r::pg_last_oid,
        "pg_trace" => c::pg_trace,
        "pg_untrace" => c::pg_untrace,
        "pg_lo_create" => l::pg_lo_create,
        "pg_locreate" => l::pg_lo_create,
        "pg_lo_unlink" => l::pg_lo_unlink,
        "pg_lounlink" => l::pg_lo_unlink,
        "pg_lo_open" => l::pg_lo_open,
        "pg_loopen" => l::pg_lo_open,
        "pg_lo_close" => l::pg_lo_close,
        "pg_loclose" => l::pg_lo_close,
        "pg_lo_read" => l::pg_lo_read,
        "pg_loread" => l::pg_lo_read,
        "pg_lo_write" => l::pg_lo_write,
        "pg_lowrite" => l::pg_lo_write,
        "pg_lo_read_all" => l::pg_lo_read_all,
        "pg_loreadall" => l::pg_lo_read_all,
        "pg_lo_import" => l::pg_lo_import,
        "pg_loimport" => l::pg_lo_import,
        "pg_lo_export" => l::pg_lo_export,
        "pg_loexport" => l::pg_lo_export,
        "pg_lo_seek" => l::pg_lo_seek,
        "pg_lo_tell" => l::pg_lo_tell,
        "pg_lo_truncate" => l::pg_lo_truncate,
        "pg_set_error_verbosity" => c::pg_set_error_verbosity,
        "pg_set_client_encoding" => c::pg_set_client_encoding,
        "pg_setclientencoding" => c::pg_set_client_encoding,
        "pg_client_encoding" => c::pg_client_encoding,
        "pg_clientencoding" => c::pg_client_encoding,
        "pg_end_copy" => c::pg_end_copy,
        "pg_put_line" => c::pg_put_line,
        "pg_copy_to" => c::pg_copy_to,
        "pg_copy_from" => c::pg_copy_from,
        "pg_escape_string" => c::pg_escape_string,
        "pg_escape_bytea" => c::pg_escape_bytea,
        "pg_unescape_bytea" => c::pg_unescape_bytea,
        "pg_escape_literal" => c::pg_escape_literal,
        "pg_escape_identifier" => c::pg_escape_identifier,
        "pg_result_error" => r::pg_result_error,
        "pg_result_error_field" => r::pg_result_error_field,
        "pg_connection_status" => c::pg_connection_status,
        "pg_transaction_status" => c::pg_transaction_status,
        "pg_connection_reset" => c::pg_connection_reset,
        "pg_cancel_query" => c::pg_cancel_query,
        "pg_connection_busy" => c::pg_connection_busy,
        "pg_send_query" => c::pg_send_query,
        "pg_send_query_params" => c::pg_send_query_params,
        "pg_send_prepare" => c::pg_send_prepare,
        "pg_send_execute" => c::pg_send_execute,
        "pg_get_result" => c::pg_get_result,
        "pg_result_status" => r::pg_result_status,
        "pg_get_notify" => c::pg_get_notify,
        "pg_get_pid" => c::pg_get_pid,
        "pg_socket" => c::pg_socket,
        "pg_consume_input" => c::pg_consume_input,
        "pg_flush" => c::pg_flush,
        "pg_meta_data" => v::pg_meta_data,
        "pg_convert" => v::pg_convert,
        "pg_insert" => v::pg_insert,
        "pg_update" => v::pg_update,
        "pg_delete" => v::pg_delete,
        "pg_select" => v::pg_select,
        "pg_set_error_context_visibility" => c::pg_set_error_context_visibility,
        "pg_result_memory_size" => r::pg_result_memory_size,
        "pg_change_password" => c::pg_change_password,
        "pg_put_copy_data" => c::pg_put_copy_data,
        "pg_put_copy_end" => c::pg_put_copy_end,
        "pg_socket_poll" => c::pg_socket_poll,
        "pg_set_chunked_rows_size" => c::pg_set_chunked_rows_size,
        "pg_close_stmt" => c::pg_close_stmt,
    }
    for name in COUNT_THEMSELVES {
        if let Some(f) = m.get_mut(name) {
            (f.min_args, f.max_args) = (0, None);
        }
    }
}

/// Functions whose bodies count their arguments, as their messages are not
/// those zpp has for the stub.
const COUNT_THEMSELVES: &[&str] = &[
    "pg_escape_bytea",
    "pg_escape_identifier",
    "pg_escape_literal",
    "pg_escape_string",
    "pg_lo_export",
    "pg_lo_import",
    "pg_lo_open",
    "pg_lo_unlink",
    "pg_loexport",
    "pg_loimport",
    "pg_loopen",
    "pg_lounlink",
    "pg_parameter_status",
];

pub(crate) fn constants() -> Vec<(&'static str, Value)> {
    let version = || Value::str(sys::version());
    let mut all = vec![
        ("PGSQL_LIBPQ_VERSION", version()),
        ("PGSQL_LIBPQ_VERSION_STR", version()),
    ];
    all.extend(INTS.iter().map(|&(name, n)| (name, Value::Int(n))));
    all
}

const INTS: &[(&str, i64)] = &[
    ("PGSQL_CONNECT_FORCE_NEW", 2),
    ("PGSQL_CONNECT_ASYNC", 4),
    ("PGSQL_ASSOC", 1),
    ("PGSQL_NUM", 2),
    ("PGSQL_BOTH", 3),
    ("PGSQL_NOTICE_LAST", 1),
    ("PGSQL_NOTICE_ALL", 2),
    ("PGSQL_NOTICE_CLEAR", 3),
    ("PGSQL_CONNECTION_BAD", 1),
    ("PGSQL_CONNECTION_OK", 0),
    ("PGSQL_CONNECTION_STARTED", 2),
    ("PGSQL_CONNECTION_MADE", 3),
    ("PGSQL_CONNECTION_AWAITING_RESPONSE", 4),
    ("PGSQL_CONNECTION_AUTH_OK", 5),
    ("PGSQL_CONNECTION_SSL_STARTUP", 7),
    ("PGSQL_CONNECTION_SETENV", 6),
    ("PGSQL_POLLING_FAILED", 0),
    ("PGSQL_POLLING_READING", 1),
    ("PGSQL_POLLING_WRITING", 2),
    ("PGSQL_POLLING_OK", 3),
    ("PGSQL_POLLING_ACTIVE", 4),
    ("PGSQL_TRANSACTION_IDLE", 0),
    ("PGSQL_TRANSACTION_ACTIVE", 1),
    ("PGSQL_TRANSACTION_INTRANS", 2),
    ("PGSQL_TRANSACTION_INERROR", 3),
    ("PGSQL_TRANSACTION_UNKNOWN", 4),
    ("PGSQL_ERRORS_TERSE", 0),
    ("PGSQL_ERRORS_DEFAULT", 1),
    ("PGSQL_ERRORS_VERBOSE", 2),
    ("PGSQL_ERRORS_SQLSTATE", 3),
    ("PGSQL_SEEK_SET", 0),
    ("PGSQL_SEEK_CUR", 1),
    ("PGSQL_SEEK_END", 2),
    ("PGSQL_STATUS_LONG", 1),
    ("PGSQL_STATUS_STRING", 2),
    ("PGSQL_EMPTY_QUERY", 0),
    ("PGSQL_COMMAND_OK", 1),
    ("PGSQL_TUPLES_OK", 2),
    ("PGSQL_TUPLES_CHUNK", 12),
    ("PGSQL_COPY_OUT", 3),
    ("PGSQL_COPY_IN", 4),
    ("PGSQL_BAD_RESPONSE", 5),
    ("PGSQL_NONFATAL_ERROR", 6),
    ("PGSQL_FATAL_ERROR", 7),
    ("PGSQL_DIAG_SEVERITY", 83),
    ("PGSQL_DIAG_SQLSTATE", 67),
    ("PGSQL_DIAG_MESSAGE_PRIMARY", 77),
    ("PGSQL_DIAG_MESSAGE_DETAIL", 68),
    ("PGSQL_DIAG_MESSAGE_HINT", 72),
    ("PGSQL_DIAG_STATEMENT_POSITION", 80),
    ("PGSQL_DIAG_INTERNAL_POSITION", 112),
    ("PGSQL_DIAG_INTERNAL_QUERY", 113),
    ("PGSQL_DIAG_CONTEXT", 87),
    ("PGSQL_DIAG_SOURCE_FILE", 70),
    ("PGSQL_DIAG_SOURCE_LINE", 76),
    ("PGSQL_DIAG_SOURCE_FUNCTION", 82),
    ("PGSQL_DIAG_SCHEMA_NAME", 115),
    ("PGSQL_DIAG_TABLE_NAME", 116),
    ("PGSQL_DIAG_COLUMN_NAME", 99),
    ("PGSQL_DIAG_DATATYPE_NAME", 100),
    ("PGSQL_DIAG_CONSTRAINT_NAME", 110),
    ("PGSQL_DIAG_SEVERITY_NONLOCALIZED", 86),
    ("PGSQL_CONV_IGNORE_DEFAULT", 2),
    ("PGSQL_CONV_FORCE_NULL", 4),
    ("PGSQL_CONV_IGNORE_NOT_NULL", 8),
    ("PGSQL_DML_ESCAPE", 4096),
    ("PGSQL_DML_NO_CONV", 256),
    ("PGSQL_DML_EXEC", 512),
    ("PGSQL_DML_ASYNC", 1024),
    ("PGSQL_DML_STRING", 2048),
    ("PGSQL_TRACE_SUPPRESS_TIMESTAMPS", 1),
    ("PGSQL_TRACE_REGRESS_MODE", 2),
    ("PGSQL_SHOW_CONTEXT_NEVER", 0),
    ("PGSQL_SHOW_CONTEXT_ERRORS", 1),
    ("PGSQL_SHOW_CONTEXT_ALWAYS", 2),
];

/// The message a use of the constant is deprecated with.
pub(crate) fn constant_deprecation(name: &[u8]) -> Option<String> {
    (name == b"PGSQL_LIBPQ_VERSION_STR").then(|| {
        "Constant PGSQL_LIBPQ_VERSION_STR is deprecated since 8.0, as it is the same as \
         PGSQL_LIBPQ_VERSION"
            .into()
    })
}
