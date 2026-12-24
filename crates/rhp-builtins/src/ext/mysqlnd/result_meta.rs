//! Port of mysqlnd_result_meta.c: the columns of a result.

use std::cell::Cell;
use std::rc::Rc;

use rhp_values::{mem, ArrayKey};

use super::connection::ConnData;
use super::enum_n_def::*;
use super::ps_codec::known_type;
use super::structs::*;
use super::wireprotocol::{rset_field_read, ResField};

/// `MYSQLND_RES_METADATA`. The columns do not change once they are read, so
/// `clone_metadata` is a clone.
#[derive(Clone)]
pub(crate) struct ResMetadata {
    pub(crate) fields: Rc<[Field]>,
    current_field: Cell<u32>,
}

/// `mysqlnd_res_meta::read_metadata`.
pub(super) fn read_metadata(
    conn: &ConnData,
    cx: &mut Cx,
    field_count: u32,
) -> Result<ResMetadata, Fail> {
    // A count the server only claims allocates nothing.
    let mut fields = Vec::with_capacity(field_count.min(256) as usize);
    for _ in 0..field_count {
        let mut field = match rset_field_read(conn, cx, false)? {
            ResField::Field(f) => f,
            ResField::Skipped => continue,
            ResField::Error(e) => {
                conn.error_info
                    .set_client_error(e.error_no, &e.sqlstate, &e.error);
                return Err(Fail);
            }
        };
        if !known_type(field.type_) {
            cx.warn(format!(
                "Unknown type {} sent by the server. Please send a report to the developers",
                field.type_
            ));
            return Err(Fail);
        }
        // A numeric name is an integer key.
        if let ArrayKey::Int(n) = ArrayKey::from_bytes(field.name.as_bytes()) {
            field.num_key = Some(n);
        }
        fields.push(*field);
        if mem::hard_oom_pending() {
            return Err(Fail);
        }
    }
    Ok(ResMetadata {
        fields: fields.into(),
        current_field: Cell::new(0),
    })
}

impl ResMetadata {
    /// `mysqlnd_res_meta::fetch_field`: the next column.
    pub(crate) fn fetch_field(&self) -> Option<&Field> {
        let n = self.current_field.get();
        let f = self.fields.get(n as usize)?;
        self.current_field.set(n + 1);
        Some(f)
    }

    /// `mysqlnd_res_meta::field_tell`.
    pub(crate) fn field_tell(&self) -> u32 {
        self.current_field.get()
    }

    /// `mysqlnd_res_meta::field_seek`: where it was before.
    pub(crate) fn field_seek(&self, field_offset: u32) -> u32 {
        self.current_field.replace(field_offset)
    }
}
