//! The persistent connections of pdo_dbh.c: `EG(persistent_list)`, as far
//! as PDO uses it. A connection belongs to the thread that made it. Between
//! requests it holds no value of a request: a connection of its last object
//! drops the statement of a failed `query()` and what its driver has from
//! the script (`persistent_shutdown`), and it refuses a statement class.

use std::cell::RefCell;
use std::rc::Rc;

use indexmap::IndexMap;

use super::{Cx, Dbh};
use crate::ext::mysqlnd::structs::c_str;

thread_local! {
    static PERSISTENT_LIST: RefCell<List> = RefCell::default();
}

#[derive(Default)]
struct List(IndexMap<Vec<u8>, Rc<Dbh>>);

impl Drop for List {
    /// The thread ends: zend_hash_graceful_reverse_destroy. The connections
    /// close, whoever still holds a handle (an object of a cycle keeps its
    /// own until its memory goes).
    fn drop(&mut self) {
        while let Some((_, dbh)) = self.0.pop() {
            drop(dbh.driver.take());
        }
    }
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
    let part = |s: Option<&[u8]>| Some(c_str(s.unwrap_or_default()).to_vec());
    let parts = [
        part(username),
        part(password),
        user_key.and_then(|k| part(Some(k))),
    ];
    for part in parts.into_iter().flatten() {
        key.push(b':');
        key.extend(part);
    }
    key
}

/// The connection of `key`, if there is one and it still works.
pub(super) fn find(cx: &mut Cx, key: &[u8]) -> Option<Rc<Dbh>> {
    let dbh = PERSISTENT_LIST.with(|l| l.borrow().0.get(key).cloned())?;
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
    let old = PERSISTENT_LIST.with(|l| l.borrow_mut().0.insert(key.to_vec(), dbh.clone()));
    drop(old);
}

/// The list's reference of `dbh` goes, if it has one.
pub(super) fn remove(key: &[u8], dbh: &Rc<Dbh>) {
    // (The thread may be ending.)
    let old = PERSISTENT_LIST.try_with(|l| {
        let l = &mut l.borrow_mut().0;
        let listed = l.get(key).is_some_and(|d| Rc::ptr_eq(d, dbh));
        listed.then(|| l.shift_remove(key)).flatten()
    });
    if let Ok(Some(dbh)) = old {
        dbh.refcount.set(dbh.refcount.get().saturating_sub(1));
    }
}
