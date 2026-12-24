//! The persistent connections of pdo_dbh.c: `EG(persistent_list)`, as far
//! as PDO uses it. A connection belongs to the thread that made it. Between
//! requests it holds no value of a request: a connection of its last object
//! drops the statement of a failed `query()` and what its driver has from
//! the script (`persistent_shutdown`), and it refuses a statement class.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::{Cx, Dbh};
use crate::ext::mysqlnd::structs::c_str;

thread_local! {
    static PERSISTENT_LIST: RefCell<HashMap<Vec<u8>, Rc<Dbh>>> = RefCell::default();
}

/// The key of a connection: `PDO:DBH:DSN=…`, of C strings.
pub(super) fn hash_key(
    dsn: &[u8],
    username: Option<&[u8]>,
    password: Option<&[u8]>,
    user_key: Option<&[u8]>,
) -> Vec<u8> {
    let mut key = b"PDO:DBH:DSN=".to_vec();
    key.extend_from_slice(c_str(dsn));
    for part in [
        Some(username.unwrap_or_default()),
        Some(password.unwrap_or_default()),
        user_key,
    ] {
        if let Some(part) = part {
            key.push(b':');
            key.extend_from_slice(c_str(part));
        }
    }
    key
}

/// The connection of `key`, if there is one and it still works.
pub(super) fn find(cx: &mut Cx, key: &[u8]) -> Option<Rc<Dbh>> {
    let dbh = PERSISTENT_LIST.with(|l| l.borrow().get(key).cloned())?;
    let drv = dbh.driver()?;
    if drv.check_liveness(cx) {
        return Some(dbh);
    }
    remove(key, &dbh);
    if dbh.refcount.get() == 0 {
        drv.close(cx);
    }
    None
}

/// `zend_register_persistent_resource`
pub(super) fn register(key: &[u8], dbh: &Rc<Dbh>) {
    let old = PERSISTENT_LIST.with(|l| l.borrow_mut().insert(key.to_vec(), dbh.clone()));
    drop(old);
}

/// The list's reference of `dbh` goes, if it has one.
pub(super) fn remove(key: &[u8], dbh: &Rc<Dbh>) {
    // (The thread may be ending.)
    let old = PERSISTENT_LIST.try_with(|l| {
        let mut l = l.borrow_mut();
        let listed = l.get(key).is_some_and(|d| Rc::ptr_eq(d, dbh));
        listed.then(|| l.remove(key)).flatten()
    });
    if let Ok(Some(dbh)) = old {
        dbh.refcount.set(dbh.refcount.get().saturating_sub(1));
    }
}
