//! Port of mysqlnd_ps.c: prepared statements.
//!
//! A [`Stmt`] is the C's `MYSQLND_STMT`, its [`StmtData`] the
//! `MYSQLND_STMT_DATA` that a second `prepare` replaces. As in a connection
//! every method takes `&self`, and nothing is borrowed while PHP code can run
//! (a warning's handler, a parameter's `__toString`, the destructor of what
//! a bound variable held).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::Value;

use super::alloc::{self, Block};
use super::commands;
use super::connection::ConnData;
use super::enum_n_def::*;
use super::ps_codec::execute_generate_request;
use super::result::{query_read_result_set_header, result_init, Res};
use super::statistics;
use super::structs::*;
use super::tables::*;
use super::wireprotocol as wire;
use crate::zend::zpp;

const MYSQLND_NOT_BOUND_AS_BLOB: &str = "Can't send long data for non-string/non-binary data types";
const MYSQLND_STMT_NOT_PREPARED: &str = "Statement not prepared";

/// `enum_mysqlnd_stmt_state`, in the order the C compares them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum StmtState {
    Initted,
    Prepared,
    Executed,
    WaitingUseOrStore,
    UseOrStoreCalled,
    UserFetching,
}

/// `MYSQLND_PARAM_BIND`.
#[derive(Clone)]
pub(crate) struct ParamBind {
    /// The variable (a reference) or the value; `None` is `IS_UNDEF`.
    pub(crate) zv: Option<Value>,
    pub(crate) type_: u8,
    /// `MYSQLND_PARAM_BIND_BLOB_USED`
    pub(super) blob_used: bool,
}

impl ParamBind {
    pub(crate) fn new(zv: Value, type_: u8) -> ParamBind {
        ParamBind {
            zv: Some(zv),
            type_,
            blob_used: false,
        }
    }
}

/// `MYSQLND_RESULT_BIND`: the variable (a reference), or the last value
/// where `bind_one_result` bound the column. `None`: not bound.
type ResultBind = RefCell<Option<Value>>;

/// `default_rset_handler`: what reads a result nobody asked for.
#[derive(Clone, Copy)]
enum RsetHandler {
    UseResult,
    StoreResult,
}

/// `MYSQLND_STMT_DATA`.
pub(crate) struct StmtData {
    conn: RefCell<Option<Rc<ConnData>>>,
    pub(crate) stmt_id: Cell<u32>,
    /// The type of the cursor.
    pub(crate) flags: Cell<u32>,
    pub(super) state: Cell<StmtState>,
    pub(crate) result: RefCell<Option<Rc<Res>>>,
    pub(crate) field_count: Cell<u32>,
    pub(crate) param_count: Cell<u32>,
    pub(super) send_types_to_server: Cell<bool>,
    pub(super) param_bind: RefCell<Option<Vec<ParamBind>>>,
    result_bind: RefCell<Option<Rc<[ResultBind]>>>,
    pub(crate) upsert_status: UpsertStatus,
    pub(crate) error_info: ErrorInfo,
    update_max_length: Cell<bool>,
    pub(super) cursor_exists: Cell<bool>,
    default_rset_handler: Cell<RsetHandler>,
    execute_cmd_buffer: Cell<Vec<u8>>,
    execute_count: Cell<u32>,
    /// The values of a row on their way to the variables.
    row_data: Cell<Vec<Value>>,
    param_bind_block: Cell<Block>,
    result_bind_block: Cell<Block>,
    execute_cmd_buffer_block: Cell<Block>,
    block: Cell<Block>,
}

/// `MYSQLND_STMT`.
pub(crate) struct Stmt {
    data: RefCell<Rc<StmtData>>,
    block: Cell<Block>,
}

/// `mysqlnd_conn_data::stmt_init`.
pub(crate) fn mysqlnd_stmt_init(conn: &Rc<ConnData>) -> Stmt {
    Stmt {
        block: Cell::new(Block::ecalloc(alloc::SIZEOF_STMT)),
        data: RefCell::new(Rc::new(get_prepared_statement(conn))),
    }
}

/// `mysqlnd_object_factory::get_prepared_statement`.
fn get_prepared_statement(conn: &Rc<ConnData>) -> StmtData {
    let upsert_status = UpsertStatus::default();
    upsert_status.set_affected_rows_to_error();
    StmtData {
        conn: RefCell::new(Some(conn.clone())),
        stmt_id: Cell::new(0),
        flags: Cell::new(0),
        state: Cell::new(StmtState::Initted),
        result: RefCell::default(),
        field_count: Cell::new(0),
        param_count: Cell::new(0),
        send_types_to_server: Cell::new(false),
        param_bind: RefCell::default(),
        result_bind: RefCell::default(),
        upsert_status,
        error_info: ErrorInfo::default(),
        update_max_length: Cell::new(false),
        cursor_exists: Cell::new(false),
        default_rset_handler: Cell::new(RsetHandler::UseResult),
        execute_cmd_buffer: Cell::new(Vec::with_capacity(MYSQLND_NET_CMD_BUFFER_MIN_SIZE)),
        execute_count: Cell::new(0),
        row_data: Cell::default(),
        param_bind_block: Cell::default(),
        result_bind_block: Cell::default(),
        block: Cell::new(Block::ecalloc(alloc::SIZEOF_STMT_DATA)),
        execute_cmd_buffer_block: Cell::new(Block::emalloc(MYSQLND_NET_CMD_BUFFER_MIN_SIZE)),
    }
}

/// `mysqlnd_stmt_send_cursor_fetch_command`.
pub(super) fn send_cursor_fetch_command(
    stmt: &StmtData,
    conn: &ConnData,
    cx: &mut Cx,
    max_rows: u32,
) -> Status {
    let mut buf = stmt.stmt_id.get().to_le_bytes().to_vec();
    buf.extend_from_slice(&max_rows.to_le_bytes());
    commands::stmt_fetch(conn, cx, &buf)
        .inspect_err(|_| stmt.error_info.copy_from(&conn.error_info))
}

impl Stmt {
    /// `stmt->data`.
    pub(crate) fn data(&self) -> Rc<StmtData> {
        self.data.borrow().clone()
    }

    /// `mysqlnd_stmt::prepare`.
    pub(crate) fn prepare(&self, cx: &mut Cx, query: &[u8]) -> Status {
        let mut stmt = self.data();
        let conn = stmt.conn()?;
        stmt.upsert_status.set_affected_rows_to_error();
        conn.upsert_status.set_affected_rows_to_error();
        stmt.reset_errors(&conn);
        if stmt.state.get() > StmtState::Initted {
            // A new statement; the one before is closed.
            let handle = Block::ecalloc(alloc::SIZEOF_STMT);
            let new = Rc::new(get_prepared_statement(&conn));
            // tmp_swap
            drop(Block::emalloc(alloc::SIZEOF_STMT));
            let old = self.data.replace(new.clone());
            let _ = old.dtor(cx, true);
            drop(handle);
            stmt = new;
        }
        commands::stmt_prepare(&conn, cx, query)
            .inspect_err(|_| stmt.error_info.copy_from(&conn.error_info))?;
        stmt.read_prepare_response(&conn, cx)?;
        if stmt.param_count.get() != 0 {
            // mysqlnd_stmt_skip_metadata: the parameters' columns.
            for _ in 0..stmt.param_count.get() {
                wire::rset_field_read(&conn, cx, true)?;
            }
            stmt.prepare_read_eof(&conn, cx)?;
        }
        // SHOW and its like bypass the server's prepared statements and send
        // no columns yet.
        if stmt.field_count.get() != 0 {
            let result = Rc::new(result_init(stmt.field_count.get()));
            *stmt.result.borrow_mut() = Some(result.clone());
            *result.conn.borrow_mut() = Some(conn.clone());
            result.type_.set(ResType::PsBuf);
            result.read_result_metadata(&conn, cx)?;
            stmt.prepare_read_eof(&conn, cx)?;
        }
        stmt.state.set(StmtState::Prepared);
        Ok(())
    }

    /// `mysqlnd_stmt::dtor`.
    pub(crate) fn close(&self, cx: &mut Cx, implicit: bool) -> Status {
        let ret = self.data().dtor(cx, implicit);
        drop(self.block.take());
        ret
    }
}

impl StmtData {
    /// `stmt->conn`; without one a statement can do nothing.
    pub(crate) fn conn(&self) -> Result<Rc<ConnData>, Fail> {
        self.conn.borrow().clone().ok_or(Fail)
    }

    fn result(&self) -> Option<Rc<Res>> {
        self.result.borrow().clone()
    }

    /// `SET_EMPTY_ERROR` for both.
    fn reset_errors(&self, conn: &ConnData) {
        self.error_info.reset();
        conn.error_info.reset();
    }

    fn client_error(&self, err_no: u32, error: &str) -> Fail {
        self.error_info
            .set_client_error(err_no, UNKNOWN_SQLSTATE, error);
        Fail
    }

    fn out_of_sync(&self) -> Fail {
        self.client_error(CR_COMMANDS_OUT_OF_SYNC, MYSQLND_OUT_OF_SYNC)
    }

    /// The result that `query_read_result_set_header` reads the columns of.
    /// `prepare` made it, but the number of columns can have changed since,
    /// and SHOW and EXPLAIN have had no columns until now.
    pub(super) fn result_for(&self, cx: &mut Cx, field_count: u64) -> Rc<Res> {
        let result = self.result();
        if let Some(r) = &result {
            if u64::from(r.field_count) == field_count {
                return r.clone();
            }
            r.free_result(cx, true);
        }
        let new = Rc::new(result_init(field_count as u32));
        *self.result.borrow_mut() = Some(new.clone());
        new
    }

    /// The C's `memset(stmt, 0, …)` when the packets make no sense any more:
    /// the statement cannot be used again. It lets go of what it owns.
    pub(super) fn reset_to_initted(&self, cx: &mut Cx) {
        *self.result.borrow_mut() = None;
        *self.param_bind.borrow_mut() = None;
        *self.result_bind.borrow_mut() = None;
        drop(self.execute_cmd_buffer_block.take());
        drop(self.param_bind_block.take());
        drop(self.result_bind_block.take());
        cx.host.values_released();
        for n in [
            &self.stmt_id,
            &self.flags,
            &self.field_count,
            &self.param_count,
        ] {
            n.set(0);
        }
        self.cursor_exists.set(false);
        self.state.set(StmtState::Initted);
        self.free_conn(cx);
    }

    /// Gives the reference to the connection back.
    fn free_conn(&self, cx: &mut Cx) {
        let conn = self.conn.borrow_mut().take();
        if let Some(conn) = conn {
            ConnData::free_reference(conn, cx);
        }
    }

    /// `mysqlnd_stmt_check_state`.
    fn check_state(&self, conn: &ConnData) -> bool {
        let needs = if self.cursor_exists.get() {
            ConnState::Ready
        } else {
            ConnState::FetchingData
        };
        self.state.get() == StmtState::WaitingUseOrStore && conn.state.get() == needs
    }

    fn default_rset_handler(self: &Rc<Self>, cx: &mut Cx) {
        // An error is in an error info; the callers go on.
        let _ = match self.default_rset_handler.get() {
            RsetHandler::UseResult => self.use_result(),
            RsetHandler::StoreResult => self.store_result(cx),
        };
    }

    /// `mysqlnd_stmt::store_result`, with the macro's test before it: a
    /// statement without columns has nothing to store.
    pub(crate) fn mysqlnd_stmt_store_result(self: &Rc<Self>, cx: &mut Cx) -> Status {
        if self.field_count.get() == 0 {
            return Ok(());
        }
        self.store_result(cx)
    }

    /// `mysqlnd_stmt::store_result`.
    fn store_result(self: &Rc<Self>, cx: &mut Cx) -> Status {
        let conn = self.conn()?;
        let result = self.result().ok_or(Fail)?;
        if self.field_count.get() == 0 {
            return Err(Fail);
        }
        if !self.check_state(&conn) {
            return Err(self.out_of_sync());
        }
        self.default_rset_handler.set(RsetHandler::StoreResult);
        self.reset_errors(&conn);
        conn.stats.inc(STAT_PS_BUFFERED_SETS);
        if self.cursor_exists.get() {
            send_cursor_fetch_command(self, &conn, cx, u32::MAX)?;
        }
        result.type_.set(ResType::PsBuf);
        match result.store_rows(cx, &conn, true) {
            Ok(()) => {
                // As libmysql says for a SELECT.
                self.upsert_status.affected_rows.set(result.num_rows());
                self.state.set(StmtState::UseOrStoreCalled);
                Ok(())
            }
            Err(e) => {
                for error_info in [&conn.error_info, &self.error_info] {
                    error_info.set_client_error(e.error_no, &e.sqlstate, &e.error);
                }
                result.free_result_contents(cx);
                *self.result.borrow_mut() = None;
                self.state.set(StmtState::Prepared);
                Err(Fail)
            }
        }
    }

    /// `mysqlnd_stmt::get_result`: a buffered result of its own.
    pub(crate) fn get_result(&self, cx: &mut Cx) -> Option<Rc<Res>> {
        let conn = self.conn().ok()?;
        let of = self.result()?;
        if self.field_count.get() == 0 {
            return None;
        }
        if !self.check_state(&conn) {
            self.out_of_sync();
            return None;
        }
        self.reset_errors(&conn);
        conn.stats.inc(STAT_BUFFERED_SETS);
        if self.cursor_exists.get() {
            send_cursor_fetch_command(self, &conn, cx, u32::MAX).ok()?;
        }
        let result = Rc::new(result_init(of.field_count));
        let meta = of.meta.borrow().clone();
        *result.meta.borrow_mut() = meta;
        let r = result.store_result(cx, &conn, true);
        self.state.set(StmtState::Prepared);
        if r.is_err() {
            self.error_info.copy_from(&conn.error_info);
            result.free_result(cx, true);
            return None;
        }
        self.upsert_status.affected_rows.set(result.num_rows());
        Some(result)
    }

    /// `mysqlnd_stmt::more_results`.
    pub(crate) fn more_results(&self) -> bool {
        self.conn().is_ok_and(|c| c.more_results())
    }

    /// `mysqlnd_stmt::next_result`.
    pub(crate) fn next_result(&self, cx: &mut Cx) -> Status {
        let conn = self.conn()?;
        self.result().ok_or(Fail)?;
        if conn.state.get() != ConnState::NextResultPending || !conn.more_results() {
            return Err(Fail);
        }
        self.free_stmt_result(cx);
        self.execute_parse_response(cx)
    }

    /// `mysqlnd_stmt_read_prepare_response`.
    fn read_prepare_response(&self, conn: &ConnData, cx: &mut Cx) -> Status {
        let resp = wire::prepare_read(conn, cx)?;
        if let Some(e) = &resp.error {
            for error_info in [&self.error_info, &conn.error_info] {
                error_info.set_client_error(e.error_no, &e.sqlstate, &e.error);
            }
            return Err(Fail);
        }
        self.stmt_id.set(resp.stmt_id);
        conn.upsert_status.warning_count.set(resp.warning_count);
        // As libmysql does.
        self.upsert_status.affected_rows.set(0);
        self.field_count.set(resp.field_count);
        conn.field_count.set(resp.field_count);
        self.param_count.set(resp.param_count);
        Ok(())
    }

    /// `mysqlnd_stmt_prepare_read_eof`.
    fn prepare_read_eof(&self, conn: &ConnData, cx: &mut Cx) -> Status {
        match wire::eof_read(conn, cx) {
            Ok(eof) => {
                self.upsert_status.server_status.set(eof.server_status);
                self.upsert_status.warning_count.set(eof.warning_count);
                self.state.set(StmtState::Prepared);
                Ok(())
            }
            Err(Fail) => {
                if let Some(result) = self.result() {
                    result.free_result_contents(cx);
                    self.reset_to_initted(cx);
                }
                Err(Fail)
            }
        }
    }

    /// `mysqlnd_stmt_execute_parse_response`.
    fn execute_parse_response(&self, cx: &mut Cx) -> Status {
        let conn = self.conn()?;
        let ret = loop {
            conn.state.set(ConnState::QuerySent);
            let ret = query_read_result_set_header(&conn, cx, Some(self));
            match ret {
                Err(Fail) => {
                    self.error_info.copy_from(&conn.error_info);
                    self.upsert_status.reset();
                    let n = conn.upsert_status.affected_rows.get();
                    self.upsert_status.affected_rows.set(n);
                    self.state.set(StmtState::Prepared);
                    self.send_types_to_server.set(true);
                }
                Ok(()) => {
                    self.reset_errors(&conn);
                    self.upsert_status.copy_from(&conn.upsert_status);
                    self.state.set(StmtState::Executed);
                    if conn.last_query_type.get() != QueryType::Select {
                        self.field_count.set(conn.field_count.get());
                        return Ok(());
                    }
                    self.result_set_pending(&conn);
                }
            }
            // The values of a procedure's OUT parameters are skipped. The
            // server sends them only to who asks (CLIENT_PS_MULTI_RESULTS).
            if self.upsert_status.server_status.get() & SERVER_PS_OUT_PARAMS == 0 {
                break ret;
            }
            self.free_stmt_content(cx);
        };
        let n = self.upsert_status.affected_rows.get();
        if ret.is_ok() && conn.last_query_type.get() == QueryType::Upsert && n != 0 {
            conn.stats.inc_by(STAT_ROWS_AFFECTED_PS, n);
        }
        ret
    }

    /// The part of `mysqlnd_stmt_execute_parse_response` for a statement
    /// whose rows follow.
    fn result_set_pending(&self, conn: &Rc<ConnData>) {
        if let Some(result) = &*self.result.borrow() {
            result.type_.set(ResType::PsBuf);
            // For a SHOW `prepare` made no result.
            result.conn.borrow_mut().get_or_insert_with(|| conn.clone());
        }
        // The variables were bound to another number of columns.
        let field_count = conn.field_count.get();
        if field_count != self.field_count.get() {
            let binds = &mut *self.result_bind.borrow_mut();
            if let Some(old) = binds {
                let bind = |i| {
                    let b: Option<&ResultBind> = old.get(i as usize);
                    RefCell::new(b.and_then(|b| b.borrow().clone()))
                };
                let new = (0..field_count).map(bind).collect();
                *binds = Some(new);
                let mut block = self.result_bind_block.take();
                block.erealloc(field_count as usize * alloc::SIZEOF_RESULT_BIND);
                self.result_bind_block.set(block);
            }
        }
        self.field_count.set(field_count);
        if field_count == 0 {
            return;
        }
        self.state.set(StmtState::WaitingUseOrStore);
        // What reads the rows if the script does not ask for them, but
        // closes the statement.
        let mut handler = RsetHandler::UseResult;
        if self.flags.get() & CURSOR_TYPE_READ_ONLY as u32 != 0 {
            if self.upsert_status.server_status.get() & SERVER_STATUS_CURSOR_EXISTS != 0 {
                self.cursor_exists.set(true);
                conn.state.set(ConnState::Ready);
            } else {
                // A cursor was asked for, but the server sends the rows: few
                // of them, or a command that knows no cursors.
                handler = RsetHandler::StoreResult;
            }
        }
        self.default_rset_handler.set(handler);
    }

    /// `mysqlnd_stmt::execute`.
    pub(crate) fn execute(self: &Rc<Self>, cx: &mut Cx) -> Status {
        self.send_execute(cx)?;
        self.execute_parse_response(cx)
    }

    /// `mysqlnd_stmt::send_execute`.
    fn send_execute(self: &Rc<Self>, cx: &mut Cx) -> Status {
        let conn = self.conn()?;
        self.upsert_status.set_affected_rows_to_error();
        conn.upsert_status.set_affected_rows_to_error();
        if self.result.borrow().is_some()
            && self.state.get() >= StmtState::Prepared
            && self.field_count.get() != 0
        {
            let _ = self.flush(cx);
            // Executed, but not fetched. The columns come again with the
            // answer.
            if let Some(result) = self.result() {
                result.free_result_buffers();
            }
            self.state.set(StmtState::Prepared);
        } else if self.state.get() < StmtState::Prepared {
            return Err(self.out_of_sync());
        }
        let param_count = self.param_count.get();
        if param_count != 0 {
            let not_bound = match &*self.param_bind.borrow() {
                None => Err(()),
                Some(binds) => Ok(binds.iter().filter(|b| b.zv.is_none()).count()),
            };
            match not_bound {
                Ok(0) => {}
                Ok(n) => {
                    let s = if n > 1 { "s" } else { "" };
                    let msg =
                        format!("No data supplied for {n} parameter{s} in prepared statement");
                    return Err(self.client_error(CR_PARAMS_NOT_BOUND, &msg));
                }
                Err(()) => {
                    return Err(self.client_error(
                        CR_PARAMS_NOT_BOUND,
                        "No data supplied for parameters in prepared statement",
                    ))
                }
            }
        }
        let mut request = self.execute_cmd_buffer.take();
        request.clear();
        let ret = match execute_generate_request(self, cx, &mut request) {
            Ok(_block) => commands::stmt_execute(&conn, cx, &request),
            Err(Fail) => Err(self.client_error(
                CR_UNKNOWN_ERROR,
                "Couldn't generate the request. Possibly OOM.",
            )),
        };
        // A buffer that had to grow is the request's only.
        request.clear();
        request.shrink_to(MYSQLND_NET_CMD_BUFFER_MIN_SIZE);
        self.execute_cmd_buffer.set(request);
        if ret.is_err() {
            self.error_info.copy_from(&conn.error_info);
            return Err(Fail);
        }
        self.execute_count
            .set(self.execute_count.get().wrapping_add(1));
        Ok(())
    }

    /// `mysqlnd_stmt::use_result`.
    fn use_result(self: &Rc<Self>) -> Status {
        let conn = self.conn()?;
        let result = self.result().ok_or(Fail)?;
        if self.field_count.get() == 0 || !self.check_state(&conn) {
            conn.error_info.set_client_error(
                CR_COMMANDS_OUT_OF_SYNC,
                UNKNOWN_SQLSTATE,
                MYSQLND_OUT_OF_SYNC,
            );
            return Err(Fail);
        }
        self.error_info.reset();
        conn.stats.inc(STAT_PS_UNBUFFERED_SETS);
        result.use_result(Some(self));
        self.state.set(StmtState::UseOrStoreCalled);
        Ok(())
    }

    /// `mysqlnd_stmt::fetch`: the next row into the bound variables.
    /// `Ok(false)`: there is none.
    pub(crate) fn fetch(self: &Rc<Self>, cx: &mut Cx) -> Result<bool, Fail> {
        let conn = self.conn()?;
        if self.result.borrow().is_none() || self.state.get() < StmtState::WaitingUseOrStore {
            return Err(self.out_of_sync());
        }
        if self.state.get() == StmtState::WaitingUseOrStore {
            self.default_rset_handler(cx);
        }
        self.state.set(StmtState::UserFetching);
        self.reset_errors(&conn);
        let result = self.result().ok_or(Fail)?;
        let binds = self.result_bind.borrow().clone();
        let Some(binds) = binds else {
            return result.skip_row(cx);
        };
        let mut row = self.row_data.take();
        row.clear();
        let ret = result.fetch_row(cx, |_, v| row.push(v));
        if ret == Ok(true) {
            for (bind, v) in binds.iter().zip(row.drain(..)) {
                let zv = bind.borrow().clone();
                match zv {
                    Some(zv @ Value::Ref(_)) => {
                        let r = zpp::try_assign_ref(cx.host, &[zv], 0, v);
                        cx.hold(r);
                    }
                    Some(_) => drop(bind.replace(Some(v))),
                    None => {}
                }
            }
        }
        self.row_data.set(row);
        ret
    }

    /// `mysqlnd_stmt::reset`.
    pub(crate) fn reset(self: &Rc<Self>, cx: &mut Cx) -> Status {
        let conn = self.conn()?;
        self.reset_errors(&conn);
        let mut ret = Ok(());
        if self.stmt_id.get() != 0 {
            // The long data that was sent.
            for b in self.param_bind.borrow_mut().iter_mut().flatten() {
                b.blob_used = false;
            }
            let _ = self.flush(cx);
            // The result stays usable until the statement is executed again.
            if conn.state.get() == ConnState::Ready {
                ret = commands::stmt_reset(&conn, cx, self.stmt_id.get())
                    .inspect_err(|_| self.error_info.copy_from(&conn.error_info));
            }
            self.upsert_status.copy_from(&conn.upsert_status);
        }
        ret
    }

    /// Reads what the server still sends for this statement.
    fn clean_the_line(self: &Rc<Self>, cx: &mut Cx) {
        loop {
            if self.state.get() == StmtState::WaitingUseOrStore {
                self.default_rset_handler(cx);
                self.state.set(StmtState::UserFetching);
            }
            if let Some(result) = self.result() {
                result.skip_result(cx);
            }
            if !(self.more_results() && self.next_result(cx).is_ok()) {
                break;
            }
        }
    }

    /// `mysqlnd_stmt::flush`.
    pub(crate) fn flush(self: &Rc<Self>, cx: &mut Cx) -> Status {
        self.conn()?;
        if self.stmt_id.get() != 0 {
            self.clean_the_line(cx);
        }
        Ok(())
    }

    /// `mysqlnd_stmt::send_long_data`.
    pub(crate) fn send_long_data(&self, cx: &mut Cx, param_no: u32, data: &[u8]) -> Status {
        let conn = self.conn()?;
        self.reset_errors(&conn);
        if self.state.get() < StmtState::Prepared {
            return Err(self.client_error(CR_NO_PREPARE_STMT, MYSQLND_STMT_NOT_PREPARED));
        }
        let type_ = match &*self.param_bind.borrow() {
            None => return Err(self.out_of_sync()),
            Some(b) => b.get(param_no as usize).map(|b| b.type_),
        };
        let Some(type_) = type_ else {
            return Err(self.client_error(CR_INVALID_PARAMETER_NO, "Invalid parameter number"));
        };
        if type_ != MYSQL_TYPE_LONG_BLOB {
            return Err(self.client_error(CR_INVALID_BUFFER_USE, MYSQLND_NOT_BOUND_AS_BLOB));
        }
        if conn.state.get() != ConnState::Ready {
            return Err(Fail);
        }
        if let Some(b) = self
            .param_bind
            .borrow_mut()
            .as_mut()
            .and_then(|b| b.get_mut(param_no as usize))
        {
            b.blob_used = true;
        }
        let packet_len = MYSQLND_STMT_ID_LENGTH + 2 + data.len();
        let _block = Block::emalloc(packet_len);
        let mut cmd_buf = Vec::with_capacity(packet_len);
        cmd_buf.extend_from_slice(&self.stmt_id.get().to_le_bytes());
        cmd_buf.extend_from_slice(&(param_no as u16).to_le_bytes());
        cmd_buf.extend_from_slice(data);
        commands::stmt_send_long_data(&conn, cx, &cmd_buf)
            .inspect_err(|_| self.error_info.copy_from(&conn.error_info))
    }

    /// What every function that binds checks first.
    fn check_prepared(&self) -> Result<Rc<ConnData>, Fail> {
        let conn = self.conn()?;
        if self.state.get() < StmtState::Prepared {
            return Err(self.client_error(CR_NO_PREPARE_STMT, MYSQLND_STMT_NOT_PREPARED));
        }
        Ok(conn)
    }

    /// `mysqlnd_stmt::alloc_param_bind`: `bind_parameters` calls it for its
    /// caller, who does only when it finds an error between the two.
    fn alloc_param_bind(&self) -> Block {
        Block::ecalloc(alloc::SIZEOF_PARAM_BIND)
    }

    /// The caller allocated the binds, but does not bind them.
    pub(crate) fn param_bind_unused(&self) {
        drop(self.alloc_param_bind());
    }

    /// `mysqlnd_stmt::bind_parameters`: one for each parameter.
    pub(crate) fn bind_parameters(&self, cx: &mut Cx, param_bind: Vec<ParamBind>) -> Status {
        let block = self.alloc_param_bind();
        let conn = self.check_prepared()?;
        self.reset_errors(&conn);
        if self.param_count.get() != 0 {
            let old = self.param_bind.replace(Some(param_bind));
            self.param_bind_block.set(block);
            if old.is_some() {
                drop(old);
                cx.host.values_released();
            }
            self.send_types_to_server.set(true);
        }
        Ok(())
    }

    /// `mysqlnd_stmt::bind_one_parameter`.
    #[allow(dead_code)] // for the port of pdo_mysql
    pub(crate) fn bind_one_parameter(
        &self,
        cx: &mut Cx,
        param_no: u32,
        zv: Value,
        type_: u8,
    ) -> Status {
        let conn = self.check_prepared()?;
        let param_count = self.param_count.get();
        if param_no >= param_count {
            return Err(self.client_error(CR_INVALID_PARAMETER_NO, "Invalid parameter number"));
        }
        self.reset_errors(&conn);
        let old = {
            let mut binds = self.param_bind.borrow_mut();
            if binds.is_none() {
                self.param_bind_block.set(self.alloc_param_bind());
            }
            let unbound = ParamBind {
                zv: None,
                type_: 0,
                blob_used: false,
            };
            let binds = binds.get_or_insert_with(|| vec![unbound; param_count as usize]);
            let bind = &mut binds[param_no as usize];
            if type_ == MYSQL_TYPE_LONG_BLOB {
                bind.blob_used = false;
            }
            bind.type_ = type_;
            bind.zv.replace(zv)
        };
        if old.is_some() {
            drop(old);
            cx.host.values_released();
        }
        self.send_types_to_server.set(true);
        Ok(())
    }

    /// `mysqlnd_stmt::refresh_bind_param`.
    #[allow(dead_code)] // for the port of pdo_mysql
    pub(crate) fn refresh_bind_param(&self) -> Status {
        let conn = self.check_prepared()?;
        self.reset_errors(&conn);
        if self.param_count.get() != 0 {
            self.send_types_to_server.set(true);
        }
        Ok(())
    }

    /// `mysqlnd_stmt::bind_result`: one variable for each column.
    pub(crate) fn bind_result(&self, cx: &mut Cx, vars: Vec<Value>) -> Status {
        let block = Block::ecalloc(alloc::SIZEOF_RESULT_BIND);
        let conn = self.check_prepared()?;
        self.reset_errors(&conn);
        if self.field_count.get() != 0 {
            self.separate_result_bind(cx);
            let binds = vars.into_iter().map(|v| RefCell::new(Some(v))).collect();
            *self.result_bind.borrow_mut() = Some(binds);
            self.result_bind_block.set(block);
        }
        Ok(())
    }

    /// `mysqlnd_stmt::bind_one_result`: `fetch` keeps the column's value for
    /// [`Self::bound_value`].
    #[allow(dead_code)] // for the port of pdo_mysql
    pub(crate) fn bind_one_result(&self, param_no: u32) -> Status {
        let conn = self.check_prepared()?;
        let field_count = self.field_count.get();
        if param_no >= field_count {
            return Err(self.client_error(CR_INVALID_PARAMETER_NO, "Invalid parameter number"));
        }
        self.reset_errors(&conn);
        if self.result_bind.borrow().is_none() {
            let block = Block::ecalloc(alloc::SIZEOF_RESULT_BIND);
            self.result_bind_block.set(block);
        }
        let binds = self
            .result_bind
            .borrow_mut()
            .get_or_insert_with(|| (0..field_count).map(|_| RefCell::new(None)).collect())
            .clone();
        drop(binds[param_no as usize].replace(Some(Value::Null)));
        Ok(())
    }

    /// `stmt->data->result_bind[n].zv`.
    #[allow(dead_code)] // for the port of pdo_mysql
    pub(crate) fn bound_value(&self, n: usize) -> Option<Value> {
        let binds = self.result_bind.borrow();
        let v = binds.as_ref()?.get(n)?.borrow().clone();
        v
    }

    /// `mysqlnd_stmt::num_rows`.
    pub(crate) fn num_rows(&self) -> u64 {
        self.result.borrow().as_ref().map_or(0, |r| r.num_rows())
    }

    /// `mysqlnd_stmt::data_seek`.
    pub(crate) fn data_seek(&self, row: u64) -> Status {
        self.result().ok_or(Fail)?.data_seek(row)
    }

    /// `mysqlnd_stmt::result_metadata`: a result with columns and no rows.
    pub(crate) fn result_metadata(self: &Rc<Self>) -> Option<Rc<Res>> {
        self.conn().ok()?;
        if self.field_count.get() == 0 {
            return None;
        }
        let meta = self.result()?.meta.borrow().clone()?;
        Some(Rc::new(Res::metadata_only(self, meta)))
    }

    /// `mysqlnd_stmt::attr_set`.
    pub(crate) fn attr_set(&self, attr_type: i64, value: i64) -> Status {
        match attr_type {
            STMT_ATTR_UPDATE_MAX_LENGTH => self.update_max_length.set(value as u8 != 0),
            STMT_ATTR_CURSOR_TYPE
                if (CURSOR_TYPE_NO_CURSOR..=CURSOR_TYPE_READ_ONLY).contains(&value) =>
            {
                self.flags.set(value as u32)
            }
            _ => return Err(self.client_error(CR_NOT_IMPLEMENTED, "Not implemented")),
        }
        Ok(())
    }

    /// `mysqlnd_stmt::attr_get`.
    pub(crate) fn attr_get(&self, attr_type: i64) -> Result<i64, Fail> {
        match attr_type {
            STMT_ATTR_UPDATE_MAX_LENGTH => Ok(self.update_max_length.get().into()),
            STMT_ATTR_CURSOR_TYPE => Ok(self.flags.get().into()),
            _ => Err(Fail),
        }
    }

    /// `mysqlnd_stmt::free_result`: frees the rows, not the result.
    pub(crate) fn free_result(self: &Rc<Self>, cx: &mut Cx) -> Status {
        self.conn()?;
        if self.result.borrow().is_none() {
            return Ok(());
        }
        if self.state.get() == StmtState::WaitingUseOrStore {
            // An implicit use_result, whose rows are skipped below.
            self.default_rset_handler.set(RsetHandler::UseResult);
            self.default_rset_handler(cx);
        }
        if self.state.get() > StmtState::WaitingUseOrStore {
            if let Some(result) = self.result() {
                result.skip_result(cx);
            }
            self.separate_result_bind(cx);
            if let Some(result) = self.result() {
                result.free_result_buffers();
            }
        }
        if self.state.get() > StmtState::Prepared {
            self.state.set(StmtState::Prepared);
        }
        Ok(())
    }

    /// `mysqlnd_stmt_separate_result_bind`: lets go of the variables.
    fn separate_result_bind(&self, cx: &mut Cx) {
        let binds = self.result_bind.borrow_mut().take();
        if binds.is_some() {
            drop(binds);
            drop(self.result_bind_block.take());
            cx.host.values_released();
        }
    }

    /// `mysqlnd_stmt::free_stmt_result`.
    fn free_stmt_result(&self, cx: &mut Cx) {
        self.separate_result_bind(cx);
        let result = self.result.borrow_mut().take();
        if let Some(result) = result {
            result.free_result(cx, true);
        }
        self.error_info.error_list.borrow_mut().clear();
    }

    /// `mysqlnd_stmt::free_stmt_content`.
    fn free_stmt_content(&self, cx: &mut Cx) {
        let binds = self.param_bind.borrow_mut().take();
        if binds.is_some() {
            drop(binds);
            drop(self.param_bind_block.take());
            cx.host.values_released();
        }
        self.free_stmt_result(cx);
    }

    /// `mysqlnd_stmt::close_on_server`.
    fn close_on_server(self: &Rc<Self>, cx: &mut Cx, implicit: bool) -> Status {
        let conn = self.conn()?;
        self.reset_errors(&conn);
        self.clean_the_line(cx);
        let mut ret = Ok(());
        if self.stmt_id.get() != 0 {
            statistics::inc_global(if implicit {
                STAT_FREE_RESULT_IMPLICIT
            } else {
                STAT_FREE_RESULT_EXPLICIT
            });
            if conn.state.get() == ConnState::Ready {
                ret = commands::stmt_close(&conn, cx, self.stmt_id.get());
            }
        }
        match self.execute_count.get() {
            0 => conn.stats.inc(STAT_PS_PREPARED_NEVER_EXECUTED),
            1 => conn.stats.inc(STAT_PS_PREPARED_ONCE_USED),
            _ => {}
        }
        drop(self.execute_cmd_buffer_block.take());
        // The statement's reference has to be the last one.
        drop(conn);
        self.free_stmt_content(cx);
        self.free_conn(cx);
        ret
    }

    /// `mysqlnd_stmt::dtor`.
    fn dtor(self: &Rc<Self>, cx: &mut Cx, implicit: bool) -> Status {
        statistics::inc_global(if implicit {
            STAT_STMT_CLOSE_IMPLICIT
        } else {
            STAT_STMT_CLOSE_EXPLICIT
        });
        let ret = self.close_on_server(cx, implicit);
        // The object of the script may still have the data, closed.
        drop(self.block.take());
        ret
    }
}
