//! ext/pdo_mysql: the port of php's pdo_mysql on ext/mysqlnd. This file is
//! pdo_mysql.c; mysql_driver.c has a file of its name here, and
//! mysql_statement.c and the scanner (mysql_sql_parser.re) get theirs with
//! the port. The driver plugs into ext/pdo ([`crate::ext::pdo::driver`]);
//! `Pdo\Mysql` is declared in PHP ([`PRELUDE_PHP`]) and its method calls
//! `__pdo_mysql`.

pub(crate) mod mysql_driver;

use rhp_values::Value;

use crate::ext::mysqlnd::connection::mysqlnd_get_client_info;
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

/// `__pdo_mysql($method, $this)`: PHP_METHOD(Pdo_Mysql, getWarningCount).
fn fn_pdo_mysql(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let cx = Cx::new(host, "Pdo\\Mysql::getWarningCount");
    construct_check(&*cx.host, &deref(&args[1]))?;
    Err(mysql_driver::not_ported())
}
