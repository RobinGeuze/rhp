//! Port of mysqli_api.c: the functions libmysqlclient's API has, in the C's
//! order. The statement functions wait for the port of mysqlnd_ps.c
//! ([`no_statements`]).

use super::mysqli_report::{php_mysqli_report_index, report_mysql_error};
use super::*;
use crate::ext::mysqlnd::connection::OptionValue;
use crate::ext::mysqlnd::enum_n_def::*;
use crate::ext::mysqlnd::structs::Field;

type R = Result<Value, Thrown>;

const FALSE: Value = Value::Bool(false);
const TRUE: Value = Value::Bool(true);

/// The link of the first argument (`MYSQLI_STATUS_VALID`).
fn valid_link(cx: &Cx, args: &[Value]) -> Result<Rc<ConnData>, Thrown> {
    Ok(fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?.1)
}

/// `if (FAIL) { MYSQLI_REPORT_MYSQL_ERROR(…); RETURN_FALSE; } RETURN_TRUE;`
fn report_status(
    cx: &mut Cx,
    conn: &ConnData,
    status: crate::ext::mysqlnd::enum_n_def::Status,
) -> R {
    if status.is_err() {
        report_mysql_error(cx, conn);
        return Ok(FALSE);
    }
    Ok(TRUE)
}

fn int(n: impl Into<i64>) -> R {
    Ok(Value::Int(n.into()))
}

/// What a function on a statement throws until mysqlnd_ps.c is ported.
pub(super) fn no_statements(cx: &Cx) -> Thrown {
    Thrown::unsupported(cx.fname, "prepared statements are not ported yet")
}

/// Stands for every function of a statement: the object is checked first, as
/// each of them does.
pub(super) fn mysqli_stmt_function(cx: &mut Cx, args: &[Value], _: bool) -> R {
    fetch_resource(cx, &arg(args, 0), ObjStatus::Valid)?;
    Err(no_statements(cx))
}

pub(super) fn mysqli_affected_rows(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    Ok(mysqli_prop::affected_rows(
        conn.upsert_status.affected_rows.get(),
    ))
}

pub(super) fn mysqli_autocommit(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let s = conn.set_autocommit(cx, conv::to_bool(&arg(args, 1)));
    report_status(cx, &conn, s)
}

pub(super) fn mysqli_change_user(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let (user, password) = (arg_bytes(args, 1), arg_bytes(args, 2));
    let dbname = arg_bytes_or_null(args, 3);
    let rc = conn.change_user(cx, Some(&user), Some(&password), dbname.as_deref(), false);
    report_mysql_error(cx, &conn);
    Ok(Value::Bool(rc.is_ok()))
}

pub(super) fn mysqli_character_set_name(cx: &mut Cx, args: &[Value], _: bool) -> R {
    Ok(Value::str(valid_link(cx, args)?.charset_name()))
}

/// `php_mysqli_close`: a persistent connection goes back to the free ones.
pub(super) fn php_mysqli_close(
    cx: &mut Cx,
    mysql: &MyMysql,
    close_type: CloseType,
    resource_status: ObjStatus,
) {
    if resource_status > ObjStatus::Initialized {
        my_g(|g| add(&g.num_links, -1));
    }
    let link = mysql.mysql.borrow_mut().take();
    let hash_key = mysql.hash_key.borrow_mut().take();
    let persistent = mysql.persistent.replace(false);
    let Some(link) = link else { return };
    // Only a connection with a key was made persistent.
    let Some(hash_key) = hash_key.filter(|_| persistent) else {
        let _ = link.close(cx, close_type);
        return;
    };
    link.data.end_psession(cx);
    if ini_bool("mysqli.rollback_on_cached_plink")
        && link.data.tx_commit_or_rollback(cx, false, 0, None).is_err()
    {
        let _ = link.close(cx, close_type);
    } else {
        my_g(|g| {
            let free = &mut *g.free_links.borrow_mut();
            match free.iter_mut().find(|(k, _)| *k == hash_key) {
                Some((_, links)) => links.push(link),
                None => free.push((hash_key, vec![link])),
            }
            add(&g.num_inactive_persistent, 1);
        });
    }
    my_g(|g| add(&g.num_active_persistent, -1));
}

pub(super) fn mysqli_close(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let link = arg(args, 0);
    let (mysql, conn) = fetch_link(cx, &link, ObjStatus::Initialized)?;
    // The last reference to the connection has to be the link's.
    drop(conn);
    let (obj, _) = fetch_resource(cx, &link, ObjStatus::Initialized)?;
    if let Some((_, status)) = obj.ptr.take() {
        php_mysqli_close(cx, &mysql, CloseType::Explicit, status);
    }
    Ok(TRUE)
}

fn commit_or_rollback(cx: &mut Cx, args: &[Value], commit: bool) -> R {
    let conn = valid_link(cx, args)?;
    let name = arg_bytes_or_null(args, 2);
    let flags = arg_int(args, 1) as u32;
    let s = conn.tx_commit_or_rollback(cx, commit, flags, name.as_deref());
    report_status(cx, &conn, s)
}

pub(super) fn mysqli_commit(cx: &mut Cx, args: &[Value], _: bool) -> R {
    commit_or_rollback(cx, args, true)
}

pub(super) fn mysqli_data_seek(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let offset = arg_int(args, 1);
    let Ok(offset) = u64::try_from(offset) else {
        let msg = "must be greater than or equal to 0";
        return Err(arg_value_error(cx, method, 2, "offset", msg));
    };
    let result = fetch_result(cx, &arg(args, 0))?;
    if !result.is_buffered() {
        return Err(Thrown::error(
            "Error",
            if method {
                "mysqli_result::data_seek() cannot be used in MYSQLI_USE_RESULT mode"
            } else {
                "mysqli_data_seek() cannot be used in MYSQLI_USE_RESULT mode"
            },
        ));
    }
    if offset >= result.num_rows() {
        return Ok(FALSE);
    }
    let _ = result.data_seek(offset);
    Ok(TRUE)
}

/// `mysqlnd_debug` does nothing in a release build of php.
pub(super) fn mysqli_debug(_: &mut Cx, _: &[Value], _: bool) -> R {
    Ok(TRUE)
}

pub(super) fn mysqli_dump_debug_info(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    Ok(Value::Bool(conn.dump_debug_info(cx).is_ok()))
}

pub(super) fn mysqli_errno(cx: &mut Cx, args: &[Value], _: bool) -> R {
    int(valid_link(cx, args)?.error_info.error_no.get())
}

pub(super) fn mysqli_error(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let error = conn.error_info.error.borrow();
    Ok(Value::str(&*error))
}

/// `php_add_field_properties`, on a new `stdClass`.
fn field_object(cx: &mut Cx, f: &Field) -> Value {
    let int = |n: u64| Value::Int(n as i64);
    let string = |s: &PhpStr| Value::Str(s.clone());
    let props = [
        ("name", string(&f.name)),
        ("orgname", string(&f.org_name)),
        ("table", string(&f.table)),
        ("orgtable", string(&f.org_table)),
        // COM_FIELD_LIST's default value, which nothing asks for.
        ("def", Value::str("")),
        ("db", string(&f.db)),
        ("catalog", Value::str("def")),
        ("max_length", Value::Int(0)),
        ("length", int(f.length)),
        ("charsetnr", int(f.charsetnr.into())),
        ("flags", int(f.flags.into())),
        ("type", int(f.type_.into())),
        ("decimals", int(f.decimals.into())),
    ];
    let props = props.map(|(k, v)| (k.as_bytes().to_vec(), v));
    cx.host.make_object(props.into())
}

pub(super) fn mysqli_fetch_field(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let result = fetch_result(cx, &arg(args, 0))?;
    let field = {
        let meta = result.meta.borrow();
        meta.as_ref().and_then(|m| m.fetch_field().cloned())
    };
    Ok(field.map_or(FALSE, |f| field_object(cx, &f)))
}

pub(super) fn mysqli_fetch_fields(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let result = fetch_result(cx, &arg(args, 0))?;
    let mut out = PhpArray::new();
    for f in result.fields().iter().flat_map(|f| f.iter()) {
        out.push(field_object(cx, f));
    }
    Ok(Value::Array(out))
}

/// The argument that names a column.
fn field_offset(cx: &Cx, args: &[Value], method: bool) -> Result<(Rc<Res>, u32), Thrown> {
    let err = |msg| Err(arg_value_error(cx, method, 2, "index", msg));
    let offset = arg_int(args, 1);
    if offset < 0 {
        return err("must be greater than or equal to 0");
    }
    let result = fetch_result(cx, &arg(args, 0))?;
    match u32::try_from(offset) {
        Ok(n) if n < result.field_count => Ok((result, n)),
        _ => err("must be less than the number of fields for this result set"),
    }
}

pub(super) fn mysqli_fetch_field_direct(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let (result, offset) = field_offset(cx, args, method)?;
    let fields = result.fields();
    let field = fields.as_ref().and_then(|f| f.get(offset as usize));
    Ok(field.map_or(FALSE, |f| field_object(cx, f)))
}

pub(super) fn mysqli_fetch_lengths(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let result = fetch_result(cx, &arg(args, 0))?;
    Ok(result.fetch_lengths().map_or(FALSE, mysqli_prop::lengths))
}

pub(super) fn mysqli_fetch_row(cx: &mut Cx, args: &[Value], method: bool) -> R {
    php_mysqli_fetch_into_hash(cx, args, method, Some(MYSQLI_NUM))
}

pub(super) fn mysqli_field_count(cx: &mut Cx, args: &[Value], _: bool) -> R {
    int(valid_link(cx, args)?.field_count.get())
}

pub(super) fn mysqli_field_seek(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let (result, offset) = field_offset(cx, args, method)?;
    if let Some(m) = &*result.meta.borrow() {
        m.field_seek(offset);
    }
    Ok(TRUE)
}

pub(super) fn mysqli_field_tell(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let result = fetch_result(cx, &arg(args, 0))?;
    let meta = result.meta.borrow();
    int(meta.as_ref().map_or(0, |m| m.field_tell()))
}

pub(super) fn mysqli_free_result(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (obj, ptr) = fetch_resource(cx, &arg(args, 0), ObjStatus::Valid)?;
    obj.ptr.take();
    if let Ptr::Result(result) = ptr {
        result.free_result(cx, false);
    }
    Ok(Value::Null)
}

pub(super) fn mysqli_get_client_info(cx: &mut Cx, args: &[Value], method: bool) -> R {
    if !method && !args.is_empty() {
        cx.docref(
            crate::E_DEPRECATED,
            "Passing connection object as an argument is deprecated",
        );
    }
    Ok(Value::str(connection::mysqlnd_get_client_info()))
}

pub(super) fn mysqli_get_client_version(_: &mut Cx, _: &[Value], _: bool) -> R {
    int(connection::mysqlnd_get_client_version())
}

pub(super) fn mysqli_get_host_info(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let info = conn.host_info.borrow();
    Ok(Value::str(info.as_deref().unwrap_or_default()))
}

pub(super) fn mysqli_get_proto_info(cx: &mut Cx, args: &[Value], _: bool) -> R {
    int(valid_link(cx, args)?.protocol_version.get())
}

pub(super) fn mysqli_get_server_info(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let version = conn.server_version.borrow();
    Ok(Value::str(version.as_deref().unwrap_or_default()))
}

pub(super) fn mysqli_get_server_version(cx: &mut Cx, args: &[Value], _: bool) -> R {
    int(valid_link(cx, args)?.get_server_version() as i64)
}

pub(super) fn mysqli_info(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    Ok(conn.info().map_or(Value::Null, Value::str))
}

/// `php_mysqli_init`
pub(super) fn php_mysqli_init(cx: &mut Cx, this: Option<&Value>) -> R {
    let obj = match this.and_then(object_handlers::object_of) {
        Some(h) => Some(mysqli_object(&*cx.host, &h)),
        None => None,
    };
    if obj.as_ref().is_some_and(|o| o.ptr.borrow().is_some()) {
        return Ok(Value::Null);
    }
    // Always persistent: a user may connect it to p:host later.
    let mysql = connection::mysqlnd_connection_init(0, true);
    let ptr = Ptr::Link(Rc::new(MyMysql::new(Some(mysql))));
    if let Some(obj) = obj {
        obj.set(ptr, ObjStatus::Initialized);
        return Ok(Value::Null);
    }
    let v = retval_resource(cx, "mysqli", ptr)?;
    if let Some(h) = object_handlers::object_of(&v) {
        mysqli_object(&*cx.host, &h).set_status(ObjStatus::Initialized);
    }
    Ok(v)
}

/// PHP_FUNCTION(mysqli_init) and PHP_METHOD(mysqli, init).
pub(super) fn mysqli_init(cx: &mut Cx, args: &[Value], method: bool) -> R {
    php_mysqli_init(cx, args.first().filter(|_| method))
}

pub(super) fn mysqli_insert_id(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    Ok(long_or_string(conn.upsert_status.last_insert_id.get()))
}

pub(super) fn mysqli_kill(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let processid = arg_int(args, 1);
    if processid <= 0 {
        let msg = "must be greater than 0";
        return Err(arg_value_error(cx, method, 2, "process_id", msg));
    }
    let conn = valid_link(cx, args)?;
    let s = conn.kill(cx, processid as u32);
    report_status(cx, &conn, s)
}

pub(super) fn mysqli_more_results(cx: &mut Cx, args: &[Value], _: bool) -> R {
    Ok(Value::Bool(valid_link(cx, args)?.more_results()))
}

pub(super) fn mysqli_next_result(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let s = conn.next_result(cx);
    report_status(cx, &conn, s)
}

pub(super) fn mysqli_num_fields(cx: &mut Cx, args: &[Value], _: bool) -> R {
    int(fetch_result(cx, &arg(args, 0))?.field_count)
}

pub(super) fn mysqli_num_rows(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let result = fetch_result(cx, &arg(args, 0))?;
    if result.is_unbuffered_pending() {
        return Err(Thrown::error(
            "Error",
            "mysqli_num_rows() cannot be used in MYSQLI_USE_RESULT mode",
        ));
    }
    Ok(long_or_string(result.num_rows()))
}

/// `mysqli_options_get_option_zval_type`: whether an option is an int;
/// `None` for one that cannot be set.
fn option_is_int(option: i64) -> Option<bool> {
    match option {
        MYSQLND_OPT_NET_CMD_BUFFER_SIZE
        | MYSQLND_OPT_NET_READ_BUFFER_SIZE
        | MYSQLND_OPT_INT_AND_FLOAT_NATIVE
        | MYSQL_OPT_CONNECT_TIMEOUT
        | MYSQL_OPT_LOCAL_INFILE
        | MYSQL_OPT_NAMED_PIPE
        | MYSQL_OPT_PROTOCOL
        | MYSQL_OPT_READ_TIMEOUT
        | MYSQL_OPT_WRITE_TIMEOUT
        | MYSQL_OPT_SSL_VERIFY_SERVER_CERT
        | MYSQL_OPT_COMPRESS
        | MYSQL_OPT_CAN_HANDLE_EXPIRED_PASSWORDS => Some(true),
        MYSQL_READ_DEFAULT_FILE
        | MYSQL_READ_DEFAULT_GROUP
        | MYSQL_INIT_COMMAND
        | MYSQL_SET_CHARSET_NAME
        | MYSQL_SERVER_PUBLIC_KEY
        | MYSQL_OPT_LOAD_DATA_LOCAL_DIR => Some(false),
        _ => None,
    }
}

pub(super) fn mysqli_options(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Initialized)?;
    // The C passes it on as an int.
    let option = i64::from(arg_int(args, 1) as i32);
    let value = arg(args, 2);
    let status = match option_is_int(option) {
        None => {
            return Err(arg_value_error(cx, method, 2, "option", "must be MYSQLI_INIT_COMMAND, MYSQLI_SET_CHARSET_NAME, MYSQLI_SERVER_PUBLIC_KEY, or one of the MYSQLI_OPT_* constants"));
        }
        Some(true) => {
            let v = crate::zend::zpp::zval_get_long(cx.host, &value)?;
            conn.set_client_option(option, OptionValue::Int(v as u32))
        }
        Some(false) => {
            let v = crate::zend::zpp::zval_get_string(cx.host, &value)?;
            conn.set_client_option(option, OptionValue::Str(Some(&v)))
        }
    };
    report_status(cx, &conn, status)
}

pub(super) fn mysqli_ping(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let rc = conn.ping(cx);
    report_mysql_error(cx, &conn);
    Ok(Value::Bool(rc.is_ok()))
}

pub(super) fn mysqli_real_connect(cx: &mut Cx, args: &[Value], _: bool) -> R {
    mysqli_nonapi::mysqli_common_connect(cx, &args[1..], args.first(), true, false)
}

pub(super) fn mysqli_real_query(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (mysql, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    let query = arg_bytes(args, 1);
    mysqli_nonapi::disable_mq(cx, &mysql, &conn);
    if conn.query(cx, &query).is_err() {
        report_mysql_error(cx, &conn);
        return Ok(FALSE);
    }
    if conn.field_count.get() == 0 && report_mode() & MYSQLI_REPORT_INDEX != 0 {
        php_mysqli_report_index(cx, &query, conn.server_status());
    }
    Ok(TRUE)
}

pub(super) fn mysqli_real_escape_string(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    Ok(Value::str(conn.escape_string(&arg_bytes(args, 1))))
}

pub(super) fn mysqli_quote_string(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let mut out = conn.escape_string(&arg_bytes(args, 1));
    out.insert(0, b'\'');
    out.push(b'\'');
    Ok(Value::str(out))
}

pub(super) fn mysqli_rollback(cx: &mut Cx, args: &[Value], _: bool) -> R {
    commit_or_rollback(cx, args, false)
}

pub(super) fn mysqli_select_db(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let s = conn.select_db(cx, &arg_bytes(args, 1));
    report_status(cx, &conn, s)
}

pub(super) fn mysqli_sqlstate(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    Ok(Value::str(conn.error_info.sqlstate_or_null()))
}

pub(super) fn mysqli_ssl_set(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Initialized)?;
    let p: [Option<Vec<u8>>; 5] =
        std::array::from_fn(|i| arg_bytes_or_null(args, i + 1).filter(|s| !s.is_empty()));
    let p = p.each_ref().map(|s| s.as_deref());
    let _ = conn.ssl_set(p[0], p[1], p[2], p[3], p[4]);
    Ok(TRUE)
}

pub(super) fn mysqli_stat(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    Ok(conn.statistic(cx).map_or(FALSE, Value::str))
}

pub(super) fn mysqli_refresh(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Initialized)?;
    let options = arg_int(args, 1) as u8;
    Ok(Value::Bool(conn.refresh(cx, options).is_ok()))
}

/// What a function that returns a result does with it.
pub(super) fn return_result(
    cx: &mut Cx,
    conn: &ConnData,
    result: Option<Rc<Res>>,
    query: Option<&[u8]>,
) -> R {
    let Some(result) = result else {
        report_mysql_error(cx, conn);
        return Ok(FALSE);
    };
    if let Some(query) = query.filter(|_| report_mode() & MYSQLI_REPORT_INDEX != 0) {
        php_mysqli_report_index(cx, query, conn.server_status());
    }
    retval_resource(cx, "mysqli_result", Ptr::Result(result))
}

pub(super) fn mysqli_store_result(cx: &mut Cx, args: &[Value], method: bool) -> R {
    // The method's helper gets the number of its arguments.
    let num_args = if method {
        arg_int(args, 1) + 1
    } else {
        args.len() as i64
    };
    if num_args == 2 {
        cx.host.emit_diagnostic(crate::E_DEPRECATED, b"Passing the $mode parameter is deprecated since 8.4, as it has been ignored since 8.1")?;
    }
    let conn = valid_link(cx, args)?;
    let result = conn.store_result(cx);
    return_result(cx, &conn, result, Some(b"from previous query"))
}

pub(super) fn mysqli_thread_id(cx: &mut Cx, args: &[Value], _: bool) -> R {
    int(valid_link(cx, args)?.thread_id.get() as i64)
}

pub(super) fn mysqli_thread_safe(_: &mut Cx, _: &[Value], _: bool) -> R {
    Ok(TRUE)
}

pub(super) fn mysqli_use_result(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let conn = valid_link(cx, args)?;
    let result = conn.use_result(cx);
    return_result(cx, &conn, result, Some(b"from previous query"))
}

pub(super) fn mysqli_warning_count(cx: &mut Cx, args: &[Value], _: bool) -> R {
    int(valid_link(cx, args)?.upsert_status.warning_count.get())
}
