//! ext/pdo_mysql: the port of php's pdo_mysql on ext/mysqlnd. This file is
//! pdo_mysql.c; mysql_driver.c and mysql_statement.c have files of their
//! names here, and the scanner (mysql_sql_parser.re) is with PDO's own in
//! [`crate::ext::pdo::pdo_sql_parser`]. The driver plugs into ext/pdo ([`crate::ext::pdo::driver`]);
//! `Pdo\Mysql` is declared in PHP ([`PRELUDE_PHP`]) and its method calls
//! `__pdo_mysql`.

pub(crate) mod mysql_driver;
mod mysql_statement;

use rhp_values::Value;

use crate::ext::mysqlnd::{self, connection::mysqlnd_get_client_info};
use crate::ext::pdo::dbh::construct_check;
use crate::ext::pdo::{deref, Cx};
use crate::{Host, Thrown};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

/// PHP_MINFO_FUNCTION(pdo_mysql), without the ini entries.
pub(crate) fn info_rows() -> Vec<(&'static str, String)> {
    vec![
        ("PDO Driver for MySQL", "enabled".into()),
        ("Client API version", mysqlnd_get_client_info()),
    ]
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register_helpers(m, &[("__pdo_mysql", fn_pdo_mysql, 2, None)]);
}

/// Runs `f` of mysqlnd. The exception that is pending (`EG(exception)`) is
/// the host's meanwhile, and what `f` adds to it stays pending.
fn nd<R>(cx: &mut Cx, f: impl FnOnce(&mut mysqlnd::structs::Cx) -> R) -> R {
    if let Some(t) = cx.pending.take() {
        cx.host.set_pending_throw(t);
    }
    let r = f(&mut mysqlnd::structs::Cx::new(&mut *cx.host, &cx.fname));
    cx.pending = cx.host.take_pending_throw();
    r
}

/// `__pdo_mysql($method, $this)`: PHP_METHOD(Pdo_Mysql, getWarningCount).
fn fn_pdo_mysql(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let dbh = construct_check(&*host, &deref(&args[1]))?;
    let conn = mysql_driver::handle_of(&dbh).and_then(|h| h.conn());
    let n = conn.map_or(0, |c| c.upsert_status.warning_count.get());
    Ok(Value::Int(n.into()))
}
