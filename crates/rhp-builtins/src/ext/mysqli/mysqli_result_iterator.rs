//! Port of mysqli_result_iterator.c: `foreach` over a result.

use rhp_values::ObjectHandle;

use super::*;
use crate::zend::internal_iterator::{self, IteratorFuncs};

/// `php_mysqli_result_iterator`
struct ResultIterator {
    result: Value,
    current_row: RefCell<Value>,
    row_num: Cell<i64>,
}

/// `php_mysqli_result_get_iterator`
pub(super) fn php_mysqli_result_get_iterator(
    host: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    if by_ref {
        return Err(Thrown::error(
            "Error",
            "An iterator cannot be used with foreach by reference",
        ));
    }
    internal_iterator::create(
        host,
        Box::new(ResultIterator {
            result: Value::Object(h.clone()),
            current_row: RefCell::new(Value::Null),
            row_num: Cell::new(-1),
        }),
    )
}

impl ResultIterator {
    fn fetch_next(&self, cx: &mut Cx) -> Result<(), Thrown> {
        let result = fetch_result(cx, &self.result)?;
        let row = php_mysqli_fetch_into_hash_aux(cx, &result, MYSQLI_ASSOC);
        if matches!(row, Value::Array(_)) {
            add(&self.row_num, 1);
        }
        let old = self.current_row.replace(row);
        drop(old);
        Ok(())
    }
}

impl IteratorFuncs for ResultIterator {
    fn valid(&self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(matches!(&*self.current_row.borrow(), Value::Array(_)))
    }

    fn current(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(Some(self.current_row.borrow().clone()))
    }

    fn key(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(Some(Value::Int(self.row_num.get())))
    }

    fn move_forward(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        let fname = host.active_function_name();
        let mut cx = Cx::new(host, &fname);
        self.fetch_next(&mut cx)?;
        cx.finish(Value::Null).map(|_| ())
    }

    fn rewind(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        let fname = host.active_function_name();
        let mut cx = Cx::new(host, &fname);
        let result = fetch_result(&cx, &self.result)?;
        if result.is_buffered() {
            let _ = result.data_seek(0);
        } else if !result.is_unbuffered_pending() {
            cx.error(
                crate::E_WARNING,
                "Data fetched with MYSQLI_USE_RESULT can be iterated only once",
            );
            return cx.finish(Value::Null).map(|_| ());
        }
        self.row_num.set(-1);
        self.fetch_next(&mut cx)?;
        cx.finish(Value::Null).map(|_| ())
    }
}
