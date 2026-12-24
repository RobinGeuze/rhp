//! Port of mysqli_driver.c: the properties of `mysqli_driver`.

use rhp_values::{conv, Value};

use super::{my_g, report_mode};
use crate::ext::mysqlnd::connection::{mysqlnd_get_client_info, mysqlnd_get_client_version};
use crate::{Host, Thrown};

const MYSQLI_VERSION_ID: i64 = 101009;

pub(super) const PROPERTIES: &[&str] = &[
    "client_info",
    "client_version",
    "driver_version",
    "report_mode",
];

/// The `read_func`s of `mysqli_driver_property_entries`.
pub(super) fn read(host: &mut dyn Host, name: &str, quiet: bool) -> Result<Option<Value>, Thrown> {
    Ok(Some(match name {
        "client_info" => Value::str(mysqlnd_get_client_info()),
        "client_version" => Value::Int(mysqlnd_get_client_version()),
        "report_mode" => Value::Int(report_mode()),
        _ if quiet => return Ok(None),
        _ => {
            host.emit_diagnostic(
                crate::E_DEPRECATED,
                b"The driver_version property is deprecated",
            )?;
            Value::Int(MYSQLI_VERSION_ID)
        }
    }))
}

/// `driver_report_write`
pub(super) fn driver_report_write(v: &Value) {
    my_g(|g| g.report_mode.set(conv::to_int(v)));
}
