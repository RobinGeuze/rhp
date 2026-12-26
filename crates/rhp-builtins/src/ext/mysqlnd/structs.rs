//! Port of the plain data of mysqlnd_structs.h: errors, upsert status,
//! column metadata, options. The C passes pointers to them around while PHP
//! code may run (a warning's error handler), so what is shared has interior
//! mutability and no borrow is held over a call.

use std::cell::{Cell, RefCell};

use rhp_values::{PhpArray, PhpStr, Value};

use super::alloc::{Block, MndStr};
use super::enum_n_def::*;
use crate::{Host, Thrown};

pub(crate) const MYSQLND_SERVER_GONE: &str = "MySQL server has gone away";
pub(crate) const MYSQLND_OUT_OF_SYNC: &str = "Commands out of sync; you can't run this command now";

/// What the C reaches through globals: the engine, and the function whose
/// name `php_error_docref` puts in front of a warning.
pub(crate) struct Cx<'a> {
    pub(crate) host: &'a mut dyn Host,
    pub(crate) fname: &'a str,
}

impl<'a> Cx<'a> {
    pub(crate) fn new(host: &'a mut dyn Host, fname: &'a str) -> Cx<'a> {
        Cx { host, fname }
    }

    /// `php_error_docref(NULL, level, msg)`. An exception an error handler
    /// throws becomes the pending one (`EG(exception)`); the C goes on.
    pub(crate) fn docref(&mut self, level: i64, msg: impl AsRef<[u8]>) {
        let m = [self.fname.as_bytes(), b"(): ", msg.as_ref()].concat();
        self.error(level, m);
    }

    /// `php_error_docref(NULL, E_WARNING, msg)`.
    pub(crate) fn warn(&mut self, msg: impl AsRef<[u8]>) {
        self.docref(crate::E_WARNING, msg);
    }

    /// `php_error(level, msg)`: without the function's name.
    pub(crate) fn error(&mut self, level: i64, msg: impl AsRef<[u8]>) {
        if let Err(t) = self.host.emit_diagnostic(level, msg.as_ref()) {
            self.host.set_pending_throw(t);
        }
    }

    /// Keeps an error of rhp's own helpers as the pending exception.
    pub(crate) fn hold<T>(&mut self, r: Result<T, Thrown>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(t) => {
                self.host.set_pending_throw(t);
                None
            }
        }
    }

    /// The function's result, or the exception that is pending.
    pub(crate) fn finish(self, v: Value) -> Result<Value, Thrown> {
        match self.host.take_pending_throw() {
            Some(t) => Err(t),
            None => Ok(v),
        }
    }
}

/// Warnings of the code that runs with the connection borrowed, raised once
/// it is not (`true`: with the function's name).
#[derive(Default)]
pub(crate) struct Diags(Vec<(bool, String)>);

impl Diags {
    pub(crate) fn docref(&mut self, msg: impl Into<String>) {
        self.0.push((true, msg.into()));
    }

    pub(crate) fn error(&mut self, msg: impl Into<String>) {
        self.0.push((false, msg.into()));
    }

    pub(crate) fn raise(self, cx: &mut Cx) {
        for (docref, msg) in self.0 {
            if docref {
                cx.warn(msg);
            } else {
                cx.error(crate::E_WARNING, msg);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn messages(&self) -> Vec<&str> {
        self.0.iter().map(|(_, m)| m.as_str()).collect()
    }
}

/// `MYSQLND_ERROR_LIST_ELEMENT`.
pub(crate) struct ErrorListElement {
    pub(crate) error: MndStr,
    pub(crate) sqlstate: [u8; MYSQLND_SQLSTATE_LENGTH],
    pub(crate) error_no: u32,
}

/// `MYSQLND_ERROR_INFO`.
#[derive(Default)]
pub(crate) struct ErrorInfo {
    pub(crate) error: RefCell<Vec<u8>>,
    /// `sqlstate[0] == '\0'` while there is none.
    pub(crate) sqlstate: Cell<[u8; MYSQLND_SQLSTATE_LENGTH]>,
    pub(crate) error_no: Cell<u32>,
    pub(crate) error_list: RefCell<Vec<ErrorListElement>>,
}

/// A C string: what comes before the first NUL.
pub(crate) fn c_str(s: &[u8]) -> &[u8] {
    match memchr::memchr(0, s) {
        Some(n) => &s[..n],
        None => s,
    }
}

impl ErrorInfo {
    /// `SET_EMPTY_ERROR`.
    pub(crate) fn reset(&self) {
        self.error_no.set(0);
        self.error.borrow_mut().clear();
        self.sqlstate.set([0; MYSQLND_SQLSTATE_LENGTH]);
        self.error_list.borrow_mut().clear();
    }

    /// `SET_CLIENT_ERROR`: the last error, and one more in the list. The
    /// number 0 resets.
    pub(crate) fn set_client_error(
        &self,
        err_no: u32,
        sqlstate: &[u8; MYSQLND_SQLSTATE_LENGTH],
        error: impl AsRef<[u8]>,
    ) {
        if err_no == 0 {
            return self.reset();
        }
        let error = c_str(error.as_ref());
        self.set(err_no, sqlstate, error);
        self.error_list.borrow_mut().push(ErrorListElement {
            error: MndStr::pestrdup(error, true),
            sqlstate: *sqlstate,
            error_no: err_no,
        });
    }

    /// `set_packet_error`, and what the C writes into the fields itself:
    /// nothing goes to the list.
    pub(crate) fn set(&self, err_no: u32, sqlstate: &[u8; MYSQLND_SQLSTATE_LENGTH], error: &[u8]) {
        self.error_no.set(err_no);
        self.sqlstate.set(*sqlstate);
        *self.error.borrow_mut() = error[..error.len().min(MYSQLND_ERRMSG_SIZE)].to_vec();
    }

    /// `COPY_CLIENT_ERROR(self, from)`.
    pub(crate) fn copy_from(&self, from: &ErrorInfo) {
        let error = from.error.borrow().clone();
        self.set_client_error(from.error_no.get(), &from.sqlstate.get(), error);
    }

    /// A copy that takes the list along: the C keeps the struct over a call
    /// that would reset it, and puts it back ([`Self::restore`]).
    pub(crate) fn save(&self) -> ErrorInfo {
        ErrorInfo {
            error: self.error.clone(),
            sqlstate: self.sqlstate.clone(),
            error_no: self.error_no.clone(),
            error_list: RefCell::new(self.error_list.take()),
        }
    }

    pub(crate) fn restore(&self, saved: ErrorInfo) {
        self.error.replace(saved.error.into_inner());
        self.sqlstate.set(saved.sqlstate.get());
        self.error_no.set(saved.error_no.get());
        self.error_list.replace(saved.error_list.into_inner());
    }

    /// `sqlstate[0] ? sqlstate : MYSQLND_SQLSTATE_NULL`.
    pub(crate) fn sqlstate_or_null(&self) -> [u8; MYSQLND_SQLSTATE_LENGTH] {
        let s = self.sqlstate.get();
        if s[0] == 0 {
            *MYSQLND_SQLSTATE_NULL
        } else {
            s
        }
    }

    pub(crate) fn has_error(&self) -> bool {
        self.error_no.get() != 0
    }
}

/// `MYSQLND_UPSERT_STATUS`.
#[derive(Default)]
pub(crate) struct UpsertStatus {
    pub(crate) warning_count: Cell<u32>,
    pub(crate) server_status: Cell<u32>,
    pub(crate) affected_rows: Cell<u64>,
    pub(crate) last_insert_id: Cell<u64>,
}

impl UpsertStatus {
    /// `UPSERT_STATUS_RESET`.
    pub(crate) fn reset(&self) {
        self.warning_count.set(0);
        self.server_status.set(0);
        self.affected_rows.set(0);
        self.last_insert_id.set(0);
    }

    /// `*self = *from`.
    pub(crate) fn copy_from(&self, from: &UpsertStatus) {
        self.warning_count.set(from.warning_count.get());
        self.server_status.set(from.server_status.get());
        self.affected_rows.set(from.affected_rows.get());
        self.last_insert_id.set(from.last_insert_id.get());
    }

    /// `UPSERT_STATUS_SET_AFFECTED_ROWS_TO_ERROR`.
    pub(crate) fn set_affected_rows_to_error(&self) {
        self.affected_rows.set(u64::MAX);
    }
}

/// `MYSQLND_FIELD`: a column's metadata. The names are php strings, so a
/// column object shares them. `def` is gone with COM_FIELD_LIST.
#[derive(Clone, Default)]
pub(crate) struct Field {
    /// `sname`, also `name`.
    pub(crate) name: PhpStr,
    /// The name as an array key when it is a decimal integer (`is_numeric`,
    /// `num_key`).
    pub(crate) num_key: Option<i64>,
    pub(crate) org_name: PhpStr,
    pub(crate) table: PhpStr,
    pub(crate) org_table: PhpStr,
    pub(crate) db: PhpStr,
    #[allow(dead_code)] // always "def": mysqli prints that
    pub(crate) catalog: PhpStr,
    pub(crate) length: u64,
    pub(crate) flags: u32,
    pub(crate) decimals: u32,
    pub(crate) charsetnr: u32,
    pub(crate) type_: u8,
}

/// `MYSQLND_SESSION_OPTIONS`.
#[derive(Default)]
pub(crate) struct SessionOptions {
    pub(crate) flags: u32,
    pub(crate) init_commands: Vec<MndStr>,
    /// The array of the pointers to them.
    pub(super) init_commands_block: Block,
    pub(crate) auth_protocol: Option<MndStr>,
    /// Kept in php's order: name to string.
    pub(crate) connect_attr: Option<PhpArray>,
    pub(super) connect_attr_block: Block,
    pub(crate) protocol: u32,
    pub(crate) charset_name: Option<MndStr>,
    pub(crate) max_allowed_packet: u32,
    pub(crate) int_and_float_native: bool,
    pub(crate) local_infile_directory: Option<MndStr>,
}

/// `MYSQLND_PACKET_HEADER`.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct PacketHeader {
    pub(crate) size: usize,
    pub(crate) packet_no: u8,
}
