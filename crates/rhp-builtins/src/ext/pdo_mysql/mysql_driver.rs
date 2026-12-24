//! Port of mysql_driver.c: the methods of a connection.

use std::rc::Rc;

use rhp_values::PhpArray;

use crate::ext::pdo::driver::DbhDriver;
use crate::ext::pdo::{Cx, Dbh};
use crate::Thrown;

/// What the driver throws until it is ported.
pub(super) fn not_ported() -> Thrown {
    Thrown::unsupported("pdo_mysql", "the driver is not ported yet")
}

/// `pdo_mysql_handle_factory`
pub(crate) fn handle_factory(
    _: &mut Cx,
    _: &Dbh,
    _: Option<&PhpArray>,
) -> Result<Option<Rc<dyn DbhDriver>>, Thrown> {
    Err(not_ported())
}
