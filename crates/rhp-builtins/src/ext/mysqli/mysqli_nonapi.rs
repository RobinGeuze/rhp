//! Port of mysqli_nonapi.c: connecting, the queries, and what only mysqlnd
//! has. mysqli_execute_query is in mysqli_api.c, with the statements.

use rhp_values::ArrayKey;

use super::mysqli_api::{return_result, valid_stmt};
use super::mysqli_exception::php_mysqli_throw_sql_exception;
use super::mysqli_report::{php_mysqli_report_index, report_mysql_error};
use super::*;
use crate::ext::mysqlnd::connection::{ConnectArgs, OptionValue};
use crate::ext::mysqlnd::enum_n_def::*;
use crate::ext::mysqlnd::{statistics, structs::c_str};
use crate::zend::zpp;

type R = Result<Value, Thrown>;

const FALSE: Value = Value::Bool(false);
const TRUE: Value = Value::Bool(true);

/// `MYSQLI_DISABLE_MQ`
pub(super) fn disable_mq(cx: &mut Cx, mysql: &MyMysql, conn: &ConnData) {
    if mysql.multi_query.get() {
        let _ = conn.set_server_option(cx, ServerOption::MultiStatementsOff);
        mysql.multi_query.set(false);
    }
}

/// `MYSQLI_ENABLE_MQ`
fn enable_mq(cx: &mut Cx, mysql: &MyMysql, conn: &ConnData) {
    if !mysql.multi_query.get() {
        let _ = conn.set_server_option(cx, ServerOption::MultiStatementsOn);
        mysql.multi_query.set(true);
    }
}

/// `php_mysqli_set_error` with the connection's error.
fn php_mysqli_set_error(conn: &ConnData) {
    let error = conn.error_info.error.borrow().clone();
    my_g(|g| {
        g.error_no.set(conn.error_info.error_no.get().into());
        g.error_msg.replace(Some(error).filter(|e| !e.is_empty()));
    });
}

/// A free persistent connection of this key.
fn pop_free_link(hash_key: &[u8]) -> Option<Mysqlnd> {
    my_g(|g| {
        let link = g
            .free_links
            .borrow_mut()
            .iter_mut()
            .find(|(k, _)| k == hash_key)
            .and_then(|(_, links)| links.pop())?;
        add(&g.num_inactive_persistent, -1);
        Some(link)
    })
}

/// `mysqli_common_connect`. `args` are the arguments behind the object.
pub(super) fn mysqli_common_connect(
    cx: &mut Cx,
    args: &[Value],
    object: Option<&Value>,
    is_real_connect: bool,
    in_ctor: bool,
) -> R {
    let obj = object
        .and_then(object_handlers::object_of)
        .map(|h| mysqli_object(&*cx.host, &h));
    if in_ctor && obj.as_ref().is_some_and(|o| o.ptr.borrow().is_some()) {
        return Err(Thrown::error("Error", "Cannot call constructor twice"));
    }
    if in_ctor && args.is_empty() {
        return mysqli_api::php_mysqli_init(cx, object);
    }
    let string = |i| arg_bytes_or_null(args, i).map(|s| c_str(&s).to_vec());
    let set = |s: Option<Vec<u8>>| s.filter(|s| !s.is_empty());
    let mut flags = 0;
    let mysql = if is_real_connect {
        let v = object.map_or(Value::Null, deref);
        // Multi-queries cannot be allowed with a connect flag.
        flags = arg_int(args, 6) as u32 & !CLIENT_MULTI_STATEMENTS;
        fetch_link(cx, &v, ObjStatus::Initialized)?.0
    } else {
        let ptr = obj.as_ref().and_then(|o| o.ptr.borrow().clone());
        match ptr {
            Some((Ptr::Link(mysql), _)) => mysql,
            _ => Rc::new(MyMysql::new(None)),
        }
    };
    flags |= CLIENT_MULTI_RESULTS;
    let socket = set(string(5)).or_else(|| ini_string("mysqli.default_socket"));
    let port = match arg_int(args, 4) {
        // ZEND_ATOL: no multipliers.
        0 => crate::main::ini::c_atol(&ini_string("mysqli.default_port").unwrap_or_default()),
        port => port,
    };
    let passwd = arg_bytes_or_null(args, 2)
        .map(|s| s.to_vec())
        .or_else(|| ini_string("mysqli.default_pw"));
    let username = string(1).or_else(|| ini_string("mysqli.default_user"));
    let dbname = arg_bytes_or_null(args, 3).map(|s| s.to_vec());
    let mut hostname = set(string(0)).or_else(|| ini_string("mysqli.default_host"));

    let status = obj
        .as_ref()
        .and_then(|o| o.ptr.borrow().as_ref().map(|p| p.1));
    if let (Some(o), Some(ObjStatus::Valid)) = (&obj, status) {
        if mysql.mysql.borrow().is_some() {
            mysqli_api::php_mysqli_close(cx, &mysql, CloseType::Implicit, ObjStatus::Valid);
            // Not connected any more, even if the new connection fails.
            o.set_status(ObjStatus::Initialized);
        }
    }

    let mut persistent = false;
    let mut reused = false;
    let mut ssl = None;
    if let Some(host) = hostname
        .as_mut()
        .filter(|h| h.len() > 2 && h[..2].eq_ignore_ascii_case(b"p:"))
    {
        host.drain(..2);
        if !ini_bool("mysqli.allow_persistent") {
            cx.warn("Persistent connections are disabled. Downgrading to normal");
        } else {
            persistent = true;
            mysql.persistent.set(true);
            let part = |s: &Option<Vec<u8>>| s.as_deref().map(c_str).unwrap_or_default().to_vec();
            let hash_key = [
                b"mysqli_".as_slice(),
                host,
                b"_",
                &part(&socket),
                port.to_string().as_bytes(),
                &part(&username),
                &part(&dbname),
                &part(&passwd),
            ]
            .concat();
            *mysql.hash_key.borrow_mut() = Some(hash_key.clone());
            if let Some(link) = pop_free_link(&hash_key) {
                // An initialized link makes room for the one that exists.
                let old = mysql.mysql.replace(None);
                if let Some(old) = old {
                    let _ = old.close(cx, CloseType::Implicit);
                }
                let conn = link.data.clone();
                let (user, pw, db) = (username.as_deref(), passwd.as_deref(), dbname.as_deref());
                if conn.change_user(cx, user, pw, db, true).is_ok() {
                    conn.restart_psession();
                    my_g(|g| add(&g.num_active_persistent, 1));
                    php_mysqli_set_error(&conn);
                    *mysql.mysql.borrow_mut() = Some(link);
                    reused = true;
                } else {
                    // The TLS settings go to the connection that replaces it.
                    let vio = conn.vio.borrow();
                    ssl = vio.ssl.then(|| {
                        let o = &vio.options;
                        [
                            &o.ssl_key,
                            &o.ssl_cert,
                            &o.ssl_ca,
                            &o.ssl_capath,
                            &o.ssl_cipher,
                        ]
                        .map(|s| s.as_deref().map(<[u8]>::to_vec))
                    });
                    drop(vio);
                    drop(conn);
                    let _ = link.close(cx, CloseType::Implicit);
                }
            }
        }
    }

    let mut new_connection = false;
    if !reused {
        let err = || {
            // A link without a key is not persistent.
            if mysql.hash_key.borrow_mut().take().is_some() {
                mysql.persistent.set(false);
            }
            Ok(FALSE)
        };
        let max_links = ini_long("mysqli.max_links");
        let max_persistent = ini_long("mysqli.max_persistent");
        let (num_links, num_persistent) = my_g(|g| {
            let persistent = g.num_active_persistent.get() + g.num_inactive_persistent.get();
            (g.num_links.get(), persistent)
        });
        if max_links != -1 && num_links >= max_links {
            cx.warn(format!("Too many open links ({num_links})"));
            return err();
        }
        if persistent && max_persistent != -1 && num_persistent >= max_persistent {
            cx.warn(format!("Too many open persistent links ({num_persistent})"));
            return err();
        }
        if mysql.mysql.borrow().is_none() {
            *mysql.mysql.borrow_mut() = Some(connection::mysqlnd_connection_init(0, persistent));
            new_connection = true;
        }
        // Out of the link while it connects: PHP code may run.
        let Some(link) = mysql.mysql.take() else {
            return err();
        };
        if let Some([key, cert, ca, capath, cipher]) = &ssl {
            let _ = link.data.ssl_set(
                key.as_deref(),
                cert.as_deref(),
                ca.as_deref(),
                capath.as_deref(),
                cipher.as_deref(),
            );
        }
        let connected = link.connect(
            cx,
            &ConnectArgs {
                host: hostname.as_deref(),
                user: username.as_deref(),
                passwd: passwd.as_deref(),
                db: dbname.as_deref(),
                port: port as u32,
                socket: socket.as_deref(),
                mysql_flags: flags,
            },
        );
        php_mysqli_set_error(&link.data);
        if connected.is_err() {
            let e = &link.data.error_info;
            let error = e.error.borrow().clone();
            php_mysqli_throw_sql_exception(cx, &e.sqlstate_or_null(), e.error_no.get(), &error);
            if is_real_connect {
                *mysql.mysql.borrow_mut() = Some(link);
            } else {
                let _ = link.close(cx, CloseType::Disconnected);
            }
            return err();
        }
        let allow = u32::from(ini_bool("mysqli.allow_local_infile"));
        let _ = link
            .data
            .set_client_option(MYSQL_OPT_LOCAL_INFILE, OptionValue::Int(allow));
        if let Some(dir) = ini_string("mysqli.local_infile_directory") {
            let r = crate::main::fopen_wrappers::check(cx.host, cx.fname, &dir, true);
            if cx.hold(r) == Some(true) {
                let _ = link
                    .data
                    .set_client_option(MYSQL_OPT_LOAD_DATA_LOCAL_DIR, OptionValue::Str(Some(&dir)));
            }
        }
        *mysql.mysql.borrow_mut() = Some(link);
    }

    my_g(|g| {
        if persistent && (new_connection || is_real_connect) {
            add(&g.num_active_persistent, 1);
        }
        add(&g.num_links, 1);
    });
    mysql.multi_query.set(false);
    match obj {
        Some(obj) => {
            obj.set(Ptr::Link(mysql), ObjStatus::Valid);
            Ok(TRUE)
        }
        None => retval_resource(cx, "mysqli", Ptr::Link(mysql)),
    }
}

/// PHP_FUNCTION(mysqli_connect) and mysqli::connect().
pub(super) fn mysqli_connect(cx: &mut Cx, args: &[Value], method: bool) -> R {
    if method {
        mysqli_common_connect(cx, &args[1..], args.first(), false, false)
    } else {
        mysqli_common_connect(cx, args, None, false, false)
    }
}

/// PHP_METHOD(mysqli, __construct): `$this`, the number of the arguments,
/// the arguments.
pub(super) fn mysqli_construct(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let n = arg_int(args, 1) as usize;
    let given = args.get(2..).unwrap_or_default();
    mysqli_common_connect(cx, &given[..n.min(given.len())], args.first(), false, true)?;
    Ok(Value::Null)
}

pub(super) fn mysqli_connect_errno(_: &mut Cx, _: &[Value], _: bool) -> R {
    Ok(Value::Int(my_g(|g| g.error_no.get())))
}

pub(super) fn mysqli_connect_error(_: &mut Cx, _: &[Value], _: bool) -> R {
    Ok(my_g(|g| {
        let e = g.error_msg.borrow();
        e.as_ref().map_or(Value::Null, Value::str)
    }))
}

pub(super) fn mysqli_fetch_array(cx: &mut Cx, args: &[Value], method: bool) -> R {
    php_mysqli_fetch_into_hash(cx, args, method, None)
}

pub(super) fn mysqli_fetch_assoc(cx: &mut Cx, args: &[Value], method: bool) -> R {
    php_mysqli_fetch_into_hash(cx, args, method, Some(MYSQLI_ASSOC))
}

pub(super) fn mysqli_fetch_column(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let col_no = arg_int(args, 1);
    let result = fetch_result(cx, &arg(args, 0))?;
    let err = |msg| Err(arg_value_error(cx, method, 2, "column", msg));
    if col_no < 0 {
        return err("must be greater than or equal to 0");
    }
    if col_no >= i64::from(result.field_count) {
        return err("must be less than the number of fields for this result set");
    }
    match php_mysqli_fetch_into_hash_aux(cx, &result, MYSQLI_NUM) {
        Value::Array(row) => Ok(row
            .get(&ArrayKey::Int(col_no))
            .cloned()
            .unwrap_or(Value::Null)),
        _ => Ok(FALSE),
    }
}

pub(super) fn mysqli_fetch_all(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let mode = args.get(1).map_or(MYSQLI_NUM, |v| conv::to_int(&deref(v)));
    let result = fetch_result(cx, &arg(args, 0))?;
    if mode == 0 || mode & !MYSQLI_BOTH != 0 {
        let msg = "must be one of MYSQLI_NUM, MYSQLI_ASSOC, or MYSQLI_BOTH";
        return Err(arg_value_error(cx, method, 2, "mode", msg));
    }
    let mut out = PhpArray::with_capacity(result.num_rows() as usize);
    rhp_values::mem::hard_limited(|| {
        while let row @ Value::Array(_) = php_mysqli_fetch_into_hash_aux(cx, &result, mode) {
            out.push(row);
            if rhp_values::mem::hard_oom_pending() {
                break;
            }
        }
    });
    Ok(Value::Array(out))
}

pub(super) fn mysqli_get_client_stats(_: &mut Cx, _: &[Value], _: bool) -> R {
    Ok(Value::Array(statistics::get_client_stats()))
}

pub(super) fn mysqli_get_connection_stats(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    Ok(Value::Array(conn.get_connection_stats()))
}

pub(super) fn mysqli_error_list(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    Ok(mysqli_prop::error_list(&conn.error_info))
}

pub(super) fn mysqli_stmt_error_list(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let stmt = fetch_stmt(cx, &arg(args, 0), ObjStatus::Initialized)?;
    Ok(mysqli_prop::error_list(&stmt.stmt.data().error_info))
}

pub(super) fn mysqli_fetch_object(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let n = |n: usize| n - usize::from(method);
    let class = match args.get(1) {
        Some(v) => zpp::class_param(cx.host, v, (cx.fname, n(2), "class"), None, false)?,
        None => None,
    }
    .unwrap_or_else(|| b"stdClass".to_vec());
    let params = match args.get(2).map(deref) {
        Some(Value::Array(a)) => a,
        None => PhpArray::new(),
        Some(v) => {
            return Err(Thrown::type_error(format!(
                "{}(): Argument #{} ($constructor_args) must be of type array, {} given",
                cx.fname,
                n(3),
                zpp::zval_value_name(&*cx.host, &v)
            )))
        }
    };
    let id = cx.host.resolve_class(&class);
    let shown = String::from_utf8_lossy(&class).into_owned();
    if !can_instantiate(cx, id, &class)? {
        return Err(Thrown::error(
            "Error",
            format!("Class {shown} cannot be instantiated"),
        ));
    }
    let has_ctor = id.is_some_and(|id| cx.host.class_has_method(id, b"__construct"));
    if !has_ctor && !params.is_empty() {
        return Err(arg_value_error(
            cx,
            method,
            3,
            "constructor_args",
            &format!(
                "must be empty when the specified class ({shown}) does not have a constructor"
            ),
        ));
    }
    let result = fetch_result(cx, &arg(args, 0))?;
    let std_class = class == b"stdClass";
    let refused = match &class[..] {
        b"Closure" => "Instantiation of class Closure is not allowed",
        // php makes one without a body, and crashes once it is used.
        b"Generator" => {
            "The \"Generator\" class is reserved for internal use and cannot be manually \
             instantiated"
        }
        _ => "",
    };
    if !refused.is_empty() {
        return Err(Thrown::error("Error", refused));
    }
    let obj = if std_class || my_g(|g| g.fetch_class_is_plain.get()) {
        // `properties = prop_table`: no class has a say in them.
        let row = result.fetch_props(cx);
        report_fetch(cx, &result);
        let props = match row {
            Ok(Some(props)) => props,
            Ok(None) => return Ok(Value::Null),
            Err(_) => return Ok(FALSE),
        };
        let obj = if std_class {
            cx.host.make_object(Vec::new())
        } else {
            cx.host.reflect_new_instance(&class, Vec::new(), false)?
        };
        if let Some(h) = object_handlers::object_of(&obj) {
            *h.borrow_mut().props_mut() = props;
        }
        obj
    } else {
        let row = match php_mysqli_fetch_into_hash_aux(cx, &result, MYSQLI_ASSOC) {
            Value::Array(row) => row,
            v => return Ok(v),
        };
        let obj = cx.host.reflect_new_instance(&class, Vec::new(), false)?;
        for (k, v) in row.iter() {
            cx.host
                .reflect_set_prop(&obj, &class, &key_bytes(&k), v.clone())?;
        }
        obj
    };
    if has_ctor {
        cx.host
            .reflect_invoke(&obj, &class, b"__construct", Value::Array(params))?;
    }
    Ok(obj)
}

/// Not an interface, a trait or abstract. Rows are fetched in a loop, so the
/// last class that passed is kept.
fn can_instantiate(cx: &mut Cx, id: Option<u32>, class: &[u8]) -> Result<bool, Thrown> {
    let Some(id) = id.filter(|id| my_g(|g| g.fetch_class.get()) != Some(*id)) else {
        return Ok(true);
    };
    let Some(plain) = instantiable(cx.host, id, class)? else {
        return Ok(false);
    };
    my_g(|g| {
        g.fetch_class.set(Some(id));
        g.fetch_class_is_plain.set(plain);
    });
    Ok(true)
}

/// Whether the class can be instantiated: then whether it has no properties
/// and no `__set`, so that a row may become its properties.
pub(crate) fn instantiable(
    host: &mut dyn Host,
    id: u32,
    class: &[u8],
) -> Result<Option<bool>, Thrown> {
    if host.class_kind(id) != Some(rhp_values::ClassKind::Class) {
        return Ok(None);
    }
    let info = host.reflect_op(b"class", &[Value::str(class)])?;
    if matches!(&info, Value::Array(info) if matches!(
        info.get(&ArrayKey::from_bytes(b"abstract")),
        Some(Value::Bool(true))
    )) {
        return Ok(None);
    }
    // `!ce->default_properties_count && !ce->__set`
    let props = host.reflect_op(b"props", &[Value::str(class)])?;
    let is_static = |p: &Value| match p {
        Value::Array(p) => matches!(p.get(&ArrayKey::Int(2)), Some(Value::Bool(true))),
        _ => false,
    };
    Ok(Some(
        matches!(&props, Value::Array(a) if a.iter().all(|(_, p)| is_static(p)))
            && !host.class_has_method(id, b"__set"),
    ))
}

fn key_bytes(k: &ArrayKey) -> Vec<u8> {
    match k {
        ArrayKey::Int(n) => n.to_string().into_bytes(),
        ArrayKey::Str(s) => s.as_bytes().to_vec(),
    }
}

pub(super) fn mysqli_multi_query(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (mysql, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    enable_mq(cx, &mysql, &conn);
    if conn.query(cx, &arg_bytes(args, 1)).is_err() {
        // Turning multi-queries off resets the error.
        let error_info = conn.error_info.save();
        report_mysql_error(cx, &conn);
        disable_mq(cx, &mysql, &conn);
        conn.error_info.restore(error_info);
        return Ok(FALSE);
    }
    Ok(TRUE)
}

/// store_result() or use_result(), by the mode.
fn fetch_mode(cx: &mut Cx, conn: &Rc<ConnData>, mode: i64) -> Option<Rc<Res>> {
    match mode & !(MYSQLI_ASYNC | MYSQLI_STORE_RESULT_COPY_DATA) {
        MYSQLI_STORE_RESULT => conn.store_result(cx),
        MYSQLI_USE_RESULT => conn.use_result(cx),
        _ => None,
    }
}

pub(super) fn mysqli_query(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let query = arg_bytes(args, 1);
    let resultmode = arg_int(args, 2);
    if query.is_empty() {
        return Err(arg_value_error(cx, method, 2, "query", "must not be empty"));
    }
    if resultmode & !MYSQLI_ASYNC != MYSQLI_USE_RESULT
        && resultmode & !(MYSQLI_ASYNC | MYSQLI_STORE_RESULT_COPY_DATA) != MYSQLI_STORE_RESULT
    {
        return Err(arg_value_error(cx, method, 3, "result_mode", "must be either MYSQLI_USE_RESULT or MYSQLI_STORE_RESULT with MYSQLI_ASYNC as an optional bitmask flag"));
    }
    let (mysql, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    disable_mq(cx, &mysql, &conn);
    if resultmode & MYSQLI_ASYNC != 0 {
        if conn.send_query(cx, &query).is_err() {
            report_mysql_error(cx, &conn);
            return Ok(FALSE);
        }
        mysql
            .async_result_fetch_type
            .set(resultmode & !MYSQLI_ASYNC);
        return Ok(TRUE);
    }
    if conn.query(cx, &query).is_err() {
        report_mysql_error(cx, &conn);
        return Ok(FALSE);
    }
    if conn.field_count.get() == 0 {
        // Not a SELECT.
        if report_mode() & MYSQLI_REPORT_INDEX != 0 {
            php_mysqli_report_index(cx, &query, conn.server_status());
        }
        return Ok(TRUE);
    }
    let result = fetch_mode(cx, &conn, resultmode);
    return_result(cx, &conn, result, Some(&query))
}

/// An array argument that is a reference: the function's own, or the
/// method's, which its helper gets in an array.
fn array_ref(args: &[Value], i: usize) -> Value {
    match args.get(i) {
        Some(Value::Array(a)) => a.get(&ArrayKey::Int(0)).cloned().unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    }
}

/// The objects of an array and their connections.
type Links = (Vec<Value>, Vec<Rc<ConnData>>);

/// The links of an array, `mysqlnd_zval_array_to_mysqlnd_array`.
fn links_of(cx: &Cx, v: &Value) -> Result<Option<Links>, Thrown> {
    let Value::Array(a) = deref(v) else {
        return Ok(None);
    };
    let (mut values, mut conns) = (Vec::new(), Vec::new());
    for (i, (_, v)) in a.iter().enumerate() {
        let elem = deref(v);
        // The C does not look behind a reference.
        if matches!(v, Value::Ref(_)) || !is_a(&*cx.host, &elem, mysqli_prop::Class::Link) {
            // The argument the position of the element names.
            const NAMES: [&str; 5] = ["read", "error", "reject", "seconds", "microseconds"];
            let name = NAMES.get(i).map_or(String::new(), |n| format!(" (${n})"));
            return Err(Thrown::type_error(format!(
                "{}(): Argument #{}{name} must be an instance of mysqli, {} given",
                cx.fname,
                i + 1,
                zpp::zval_value_name(&*cx.host, &elem)
            )));
        }
        conns.push(fetch_link(cx, &elem, ObjStatus::Valid)?.1);
        values.push(elem);
    }
    Ok(Some((values, conns)))
}

pub(super) fn mysqli_poll(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let refs: [Value; 3] = std::array::from_fn(|i| array_ref(args, i));
    let (sec, usec) = (arg_int(args, 3), arg_int(args, 4));
    for (n, name, v) in [(4, "seconds", sec), (5, "microseconds", usec)] {
        if v < 0 {
            let msg = "must be greater than or equal to 0";
            return Err(zpp::value_error(cx.fname, n, name, msg));
        }
    }
    if !refs[..2]
        .iter()
        .any(|v| matches!(deref(v), Value::Array(_)))
    {
        return Err(Thrown::error("ValueError", "No stream arrays were passed"));
    }
    let read = links_of(cx, &refs[0])?;
    let except = links_of(cx, &refs[1])?;
    let conns = |a: &Option<(Vec<Value>, Vec<Rc<ConnData>>)>| {
        a.as_ref().map(|a| a.1.clone()).unwrap_or_default()
    };
    let (poll, status) = connection::mysqlnd_poll(cx, &conns(&read), &conns(&except), sec, usec);
    let assign = |i: usize, from: &Option<(Vec<Value>, _)>, which: &[usize]| {
        let mut out = PhpArray::new();
        for &n in which {
            out.extend_one(from, n);
        }
        zpp::set_ref(&refs, i, Value::Array(out));
    };
    assign(2, &read, &poll.dont_poll);
    if read.is_some() {
        assign(0, &read, &poll.read);
    }
    if except.is_some() {
        assign(1, &except, &poll.except);
    }
    Ok(match status {
        Ok(()) => Value::Int(poll.desc_num),
        Err(_) => FALSE,
    })
}

trait ExtendOne {
    fn extend_one<T>(&mut self, from: &Option<(Vec<Value>, T)>, n: usize);
}

impl ExtendOne for PhpArray {
    fn extend_one<T>(&mut self, from: &Option<(Vec<Value>, T)>, n: usize) {
        if let Some(v) = from.as_ref().and_then(|f| f.0.get(n)) {
            self.push(v.clone());
        }
    }
}

pub(super) fn mysqli_reap_async_query(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (mysql, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    if conn.reap_query(cx).is_err() {
        report_mysql_error(cx, &conn);
        return Ok(FALSE);
    }
    if conn.field_count.get() == 0 {
        return Ok(TRUE);
    }
    let result = match mysql.async_result_fetch_type.get() {
        MYSQLI_STORE_RESULT => conn.store_result(cx),
        MYSQLI_USE_RESULT => conn.use_result(cx),
        _ => None,
    };
    return_result(cx, &conn, result, None)
}

pub(super) fn mysqli_stmt_get_result(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let stmt = valid_stmt(cx, args)?;
    let result = stmt.get_result(cx);
    mysqli_api::return_stmt_result(cx, &stmt, result)
}

pub(super) fn mysqli_get_warnings(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    if conn.upsert_status.warning_count.get() == 0 {
        return Ok(FALSE);
    }
    match mysqli_warning::php_get_warnings(cx, &conn)? {
        Some(w) => retval_resource(cx, "mysqli_warning", Ptr::Warning(w)),
        None => Ok(FALSE),
    }
}

pub(super) fn mysqli_stmt_get_warnings(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let stmt = valid_stmt(cx, args)?;
    if stmt.upsert_status.warning_count.get() == 0 {
        return Ok(FALSE);
    }
    let Ok(conn) = stmt.conn() else {
        return Ok(FALSE);
    };
    match mysqli_warning::php_get_warnings(cx, &conn)? {
        Some(w) => retval_resource(cx, "mysqli_warning", Ptr::Warning(w)),
        None => Ok(FALSE),
    }
}

pub(super) fn mysqli_set_charset(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    if conn.set_charset(cx, &arg_bytes(args, 1)).is_err() {
        report_mysql_error(cx, &conn);
        return Ok(FALSE);
    }
    Ok(TRUE)
}

pub(super) fn mysqli_get_charset(cx: &mut Cx, args: &[Value], _: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    let Some(cs) = conn.charset.get() else {
        cx.warn("The connection has no charset associated");
        return Ok(Value::Null);
    };
    let props = [
        ("charset", Value::str(cs.name)),
        ("collation", Value::str(cs.collation)),
        ("dir", Value::str("")),
        ("min_length", Value::Int(cs.char_minlen.into())),
        ("max_length", Value::Int(cs.char_maxlen.into())),
        ("number", Value::Int(0)),
        ("state", Value::Int(1)),
    ];
    let props = props.map(|(k, v)| (k.as_bytes().to_vec(), v));
    Ok(cx.host.make_object(props.into()))
}

pub(super) fn mysqli_begin_transaction(cx: &mut Cx, args: &[Value], method: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    let flags = arg_int(args, 1);
    let name = arg_bytes_or_null(args, 2);
    if flags < 0 {
        let msg = "must be one of the MYSQLI_TRANS_* constants";
        return Err(arg_value_error(cx, method, 2, "flags", msg));
    }
    if name.as_ref().is_some_and(|n| n.is_empty()) {
        return Err(arg_value_error(cx, method, 3, "name", "must not be empty"));
    }
    if conn.tx_begin(cx, flags as u32, name.as_deref()).is_err() {
        report_mysql_error(cx, &conn);
        return Ok(FALSE);
    }
    Ok(TRUE)
}

fn savepoint(cx: &mut Cx, args: &[Value], method: bool, release: bool) -> R {
    let (_, conn) = fetch_link(cx, &arg(args, 0), ObjStatus::Valid)?;
    let name = arg_bytes(args, 1);
    if name.is_empty() {
        return Err(arg_value_error(cx, method, 2, "name", "must not be empty"));
    }
    let r = if release {
        conn.tx_savepoint_release(cx, &name)
    } else {
        conn.tx_savepoint(cx, &name)
    };
    if r.is_err() {
        report_mysql_error(cx, &conn);
        return Ok(FALSE);
    }
    Ok(TRUE)
}

pub(super) fn mysqli_savepoint(cx: &mut Cx, args: &[Value], method: bool) -> R {
    savepoint(cx, args, method, false)
}

pub(super) fn mysqli_release_savepoint(cx: &mut Cx, args: &[Value], method: bool) -> R {
    savepoint(cx, args, method, true)
}

pub(super) fn mysqli_get_links_stats(_: &mut Cx, _: &[Value], _: bool) -> R {
    let mut out = PhpArray::new();
    my_g(|g| {
        let mut add = |k: &str, c: &Cell<i64>| {
            out.insert(ArrayKey::from_bytes(k.as_bytes()), Value::Int(c.get()))
        };
        add("total", &g.num_links);
        add("active_plinks", &g.num_active_persistent);
        add("cached_plinks", &g.num_inactive_persistent);
    });
    Ok(Value::Array(out))
}
