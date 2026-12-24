//! Port of mysqlnd_result.c: result sets, buffered and unbuffered.
//!
//! A buffered result keeps the rows as the server sent them, in the pool,
//! and decodes one when it is fetched; an unbuffered one keeps the last row.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::rc::{Rc, Weak};

use rustc_hash::FxHashMap;

use rhp_values::{mem, ArrayKey, PhpArray, PropTable, Value};

use super::alloc::{self, Block, MndStr};
use super::connection::ConnData;
use super::enum_n_def::*;
use super::ps::{send_cursor_fetch_command, StmtData, StmtState};
use super::result_meta::{read_metadata, ResMetadata};
use super::statistics;
use super::structs::*;
use super::tables::*;
use super::wireprotocol::{self as wire, MemoryPool, RowBuffer, RowPacket, MYSQLND_NULL_LENGTH};

/// `sizeof(zval)` and `sizeof(MYSQLND_FIELD)`.
const ZVAL_SIZE: usize = 16;
const FIELD_SIZE: usize = 152;

/// `MYSQLND_RES_BUFFERED`.
struct Buffered {
    row_buffers: Vec<RowBuffer>,
    _block: Block,
    /// One behind the last after a fetch found no more.
    current_row: usize,
}

/// `MYSQLND_RES_UNBUFFERED`.
#[derive(Default)]
struct Unbuffered {
    /// `last_row_buffer.ptr`
    has_row: bool,
    row_count: u64,
    eof_reached: bool,
    /// `row_packet->header.size`
    header_size: usize,
    /// The statement whose rows these are; it owns the result.
    stmt: Option<Weak<StmtData>>,
    /// `m.fetch_row` is [`Res::fetch_stmt_row_cursor`].
    cursor: bool,
    /// What a cursor needs of the `row_packet` before: `eof`,
    /// `warning_count`, `server_status`.
    packet: (bool, u32, u32),
    /// `row_packet`
    _block: Block,
}

/// `stored_data` or `unbuf`.
#[derive(Default)]
enum Data {
    #[default]
    None,
    Buffered(Buffered),
    Unbuffered(Unbuffered),
}

/// See [`Res::row_template`].
struct RowTemplate {
    num: bool,
    row: PhpArray,
    /// Where each column's value goes: under its number, under its name.
    positions: Vec<(Option<usize>, usize)>,
}

/// Properties with NULL for each value, and where each column's goes.
type PropsTemplate = (PropTable, Vec<usize>);

/// `MYSQLND_RES`.
pub(crate) struct Res {
    /// Kept while rows can be fetched: a result outlives the connection
    /// object of the script.
    pub(crate) conn: RefCell<Option<Rc<ConnData>>>,
    pub(crate) type_: Cell<ResType>,
    pub(crate) field_count: u32,
    pub(crate) meta: RefCell<Option<ResMetadata>>,
    data: RefCell<Data>,
    memory_pool: RefCell<MemoryPool>,
    /// The lengths of the last row's strings; empty for the binary protocol.
    lengths: RefCell<Vec<usize>>,
    template: RefCell<Option<Rc<RowTemplate>>>,
    /// See [`Res::fetch_props`].
    props_template: RefCell<Option<Rc<PropsTemplate>>>,
}

/// `mysqlnd_query_read_result_set_header`. The result becomes the
/// connection's current one, or the statement's.
pub(crate) fn query_read_result_set_header(
    conn: &ConnData,
    cx: &mut Cx,
    stmt: Option<&StmtData>,
) -> Status {
    let (error_info, upsert) = (&conn.error_info, &conn.upsert_status);
    upsert.set_affected_rows_to_error();
    let header = wire::rset_header_read(conn, cx).inspect_err(|_| {
        if !matches!(
            error_info.error_no.get(),
            CR_SERVER_GONE_ERROR | CR_CLIENT_INTERACTION_TIMEOUT
        ) {
            cx.warn("Error reading result set's header");
        }
    })?;
    if let Some(e) = header.error.as_ref().filter(|e| e.error_no != 0) {
        // An error packet has no server status, so it cannot say whether more
        // results follow. An error ends a statement, whatever it is.
        upsert
            .server_status
            .set(upsert.server_status.get() & !SERVER_MORE_RESULTS_EXISTS);
        error_info.set_client_error(e.error_no, &e.sqlstate, &e.error);
        conn.state.set(ConnState::Ready);
        return Err(Fail);
    }
    error_info.error_no.set(0);
    match header.field_count {
        MYSQLND_NULL_LENGTH => {
            conn.last_query_type.set(QueryType::LoadLocal);
            // Or the last value would be used (bug #53503).
            conn.field_count.set(0);
            conn.state.set(ConnState::SendingLoadData);
            let file = header.info_or_local_file.as_deref();
            let file = file.unwrap_or_default();
            let r = super::loaddata::handle_local_infile(conn, cx, file);
            conn.state.set(match r {
                Ok(()) | Err(true) => ConnState::Ready,
                Err(false) => ConnState::QuitSent,
            });
            conn.stats.inc(STAT_NON_RSET_QUERY);
            r.map_err(|_| Fail)
        }
        0 => {
            conn.last_query_type.set(QueryType::Upsert);
            conn.field_count.set(0);
            upsert.warning_count.set(header.warning_count);
            upsert.server_status.set(header.server_status);
            upsert.affected_rows.set(header.affected_rows);
            upsert.last_insert_id.set(header.last_insert_id);
            let info = header.info_or_local_file.as_ref();
            *conn.last_message.borrow_mut() = info.map(|m| MndStr::pestrndup(&**m, false));
            // A result set can follow.
            conn.state.set(after_result(conn));
            conn.stats.inc(STAT_NON_RSET_QUERY);
            Ok(())
        }
        n => {
            *conn.last_message.borrow_mut() = None;
            conn.stats.inc(STAT_RSET_QUERY);
            upsert.reset();
            upsert.set_affected_rows_to_error();
            conn.last_query_type.set(QueryType::Select);
            conn.state.set(ConnState::FetchingData);
            conn.field_count.set(n as u32);
            let result = match stmt {
                None => {
                    let result = Rc::new(result_init(n as u32));
                    *conn.current_result.borrow_mut() = Some(result.clone());
                    result
                }
                Some(stmt) => stmt.result_for(cx, n),
            };
            result.read_result_metadata(conn, cx).inspect_err(|_| {
                // A statement keeps its result and stays prepared.
                if stmt.is_none() && conn.current_result.borrow_mut().take().is_some() {
                    result.free_result(cx, true);
                }
            })?;
            read_fields_eof(conn, cx).inspect_err(|_| match stmt {
                None => {
                    conn.current_result.borrow_mut().take();
                }
                Some(stmt) => {
                    result.free_result_contents(cx);
                    stmt.reset_to_initted(cx);
                }
            })
        }
    }
}

/// The state behind a result: another one may follow.
fn after_result(conn: &ConnData) -> ConnState {
    if conn.more_results() {
        ConnState::NextResultPending
    } else {
        ConnState::Ready
    }
}

/// The EOF packet behind the columns, with the server's status.
pub(super) fn read_fields_eof(conn: &ConnData, cx: &mut Cx) -> Status {
    let eof = wire::eof_read(conn, cx)?;
    conn.upsert_status.warning_count.set(eof.warning_count);
    conn.upsert_status.server_status.set(eof.server_status);
    let status = |f: u32| eof.server_status & f != 0;
    conn.stats.inc(if status(SERVER_QUERY_NO_GOOD_INDEX_USED) {
        STAT_BAD_INDEX_USED
    } else if status(SERVER_QUERY_NO_INDEX_USED) {
        STAT_NO_INDEX_USED
    } else if status(SERVER_QUERY_WAS_SLOW) {
        STAT_QUERY_WAS_SLOW
    } else {
        STAT_LAST
    });
    Ok(())
}

/// `mysqlnd_result_init`.
pub(crate) fn result_init(field_count: u32) -> Res {
    Res {
        conn: RefCell::default(),
        type_: Cell::new(ResType::Normal),
        field_count,
        meta: RefCell::default(),
        data: RefCell::default(),
        memory_pool: RefCell::new(MemoryPool::new(super::globals().mempool_default_size)),
        lengths: RefCell::default(),
        template: RefCell::default(),
        props_template: RefCell::default(),
    }
}

/// The calls with which `store_result_fetch_data` lets its array grow to
/// `rows` rows, and gives back what it does not need.
fn row_buffers_block(rows: usize) -> Block {
    let mut block = Block::default();
    if rows == 0 || !alloc::collect_memory_statistics() {
        return block;
    }
    let mut allocated = 1;
    block = Block::emalloc(alloc::SIZEOF_ROW_BUFFER);
    while allocated < rows {
        allocated += allocated.min(1024);
        block.erealloc(allocated * alloc::SIZEOF_ROW_BUFFER);
    }
    if allocated > rows {
        block.erealloc(rows * alloc::SIZEOF_ROW_BUFFER);
    }
    block
}

/// Decodes a row into `out` and keeps the lengths.
fn decode(
    conn: &ConnData,
    row: &[u8],
    fields: &[Field],
    binary: bool,
    lengths: &mut Vec<usize>,
    diags: &mut Diags,
    mut out: impl FnMut(usize, Value),
) -> Status {
    if binary {
        return conn
            .stats
            .batch(|count| wire::rowp_read_binary_protocol(row, fields, count, diags, out));
    }
    let native = conn.options.borrow().int_and_float_native;
    lengths.resize(fields.len(), 0);
    conn.stats.batch(|count| {
        wire::rowp_read_text_protocol(row, fields, native, count, diags, |i, v| {
            lengths[i] = match &v {
                Value::Str(s) => s.len(),
                _ => 0,
            };
            out(i, v);
        })
    })
}

impl Res {
    fn is_ps(&self) -> bool {
        self.type_.get() != ResType::Normal
    }

    /// `mysqlnd_res::read_result_metadata`.
    pub(super) fn read_result_metadata(&self, conn: &ConnData, cx: &mut Cx) -> Status {
        *self.meta.borrow_mut() = None;
        // What the C allocates for the columns before it reads them:
        // `row_data` (mysqlnd_result_init), then the MYSQLND_FIELDs with an
        // empty one at the end (mysqlnd_result_meta_init). Too many end the
        // process, at the hard memory limit.
        let fields = self.field_count.wrapping_add(1) as usize;
        for size in [self.field_count as usize * ZVAL_SIZE, fields * FIELD_SIZE] {
            if !mem::alloc_check(size + wire::ARENA_HEADER) {
                return Err(Fail);
            }
        }
        let meta = mem::hard_limited(|| read_metadata(conn, cx, self.field_count))?;
        *self.meta.borrow_mut() = Some(meta);
        Ok(())
    }

    /// `mysqlnd_res::fetch_lengths`.
    pub(crate) fn fetch_lengths(&self) -> Option<Vec<usize>> {
        let has = !self.is_ps()
            && match &*self.data.borrow() {
                Data::Buffered(b) => b.current_row != 0 && b.current_row <= b.row_buffers.len(),
                Data::Unbuffered(u) => u.stmt.is_none() && (u.has_row || u.eof_reached),
                Data::None => false,
            };
        has.then(|| {
            let mut l = self.lengths.borrow().clone();
            l.resize(self.field_count as usize, 0);
            l
        })
    }

    /// `mysqlnd_res::fetch_row`: hands each value of the next row to `out`.
    /// `Ok(false)`: there is none.
    pub(crate) fn fetch_row(
        &self,
        cx: &mut Cx,
        out: impl FnMut(usize, Value),
    ) -> Result<bool, Fail> {
        self.fetch(cx, Some(out))
    }

    /// `fetch_row` without a place for the values: the row is not decoded.
    pub(super) fn skip_row(&self, cx: &mut Cx) -> Result<bool, Fail> {
        self.fetch(cx, None::<fn(usize, Value)>)
    }

    fn fetch(&self, cx: &mut Cx, out: Option<impl FnMut(usize, Value)>) -> Result<bool, Fail> {
        let conn = self.conn.borrow().clone();
        let Some(conn) = conn else {
            return Ok(false);
        };
        let cursor = match &*self.data.borrow() {
            Data::Unbuffered(u) if u.cursor => u.stmt.as_ref().and_then(Weak::upgrade),
            _ => None,
        };
        if let Some(stmt) = cursor {
            return self.fetch_stmt_row_cursor(cx, &stmt, &conn, out);
        }
        let mut diags = Diags::default();
        let r = match &mut *self.data.borrow_mut() {
            Data::Buffered(set) => self.fetch_buffered(&conn, set, &mut diags, out),
            Data::Unbuffered(set) => self.fetch_unbuffered(&conn, set, &mut diags, out),
            Data::None => Ok(false),
        };
        diags.raise(cx);
        conn.raise_tls_errors(cx);
        r
    }

    /// `mysqlnd_result_buffered::fetch_row`.
    fn fetch_buffered(
        &self,
        conn: &ConnData,
        set: &mut Buffered,
        diags: &mut Diags,
        out: Option<impl FnMut(usize, Value)>,
    ) -> Result<bool, Fail> {
        let Some(row) = set.row_buffers.get(set.current_row) else {
            set.current_row = set.row_buffers.len() + 1;
            return Ok(false);
        };
        if let Some(out) = out {
            let (pool, meta) = (self.memory_pool.borrow(), self.meta.borrow());
            let fields = meta.as_ref().map_or(&[][..], |m| &m.fields);
            decode(
                conn,
                pool.row(*row),
                fields,
                self.is_ps(),
                &mut self.lengths.borrow_mut(),
                diags,
                out,
            )?;
        }
        set.current_row += 1;
        statistics::inc_global(if self.is_ps() {
            STAT_ROWS_FETCHED_FROM_CLIENT_PS_BUF
        } else {
            STAT_ROWS_FETCHED_FROM_CLIENT_NORMAL_BUF
        });
        Ok(true)
    }

    /// `mysqlnd_result_unbuffered::fetch_row`.
    fn fetch_unbuffered(
        &self,
        conn: &ConnData,
        set: &mut Unbuffered,
        diags: &mut Diags,
        out: Option<impl FnMut(usize, Value)>,
    ) -> Result<bool, Fail> {
        if set.eof_reached {
            return Ok(false);
        }
        if conn.state.get() != ConnState::FetchingData {
            conn.error_info.set_client_error(
                CR_COMMANDS_OUT_OF_SYNC,
                UNKNOWN_SQLSTATE,
                MYSQLND_OUT_OF_SYNC,
            );
            return Err(Fail);
        }
        let pool = &mut *self.memory_pool.borrow_mut();
        pool.clear();
        let packet = wire::rowp_read(conn, pool, &mut set.header_size, self.is_ps(), diags);
        match packet {
            Ok(RowPacket::Row(row)) => {
                set.has_row = true;
                conn.stats.inc(if self.is_ps() {
                    STAT_ROWS_FETCHED_FROM_CLIENT_PS_UNBUF
                } else {
                    STAT_ROWS_FETCHED_FROM_CLIENT_NORMAL_UNBUF
                });
                if let Some(out) = out {
                    let meta = self.meta.borrow();
                    let fields = meta.as_ref().map_or(&[][..], |m| &m.fields);
                    let lengths = &mut self.lengths.borrow_mut();
                    decode(
                        conn,
                        pool.row(row),
                        fields,
                        self.is_ps(),
                        lengths,
                        diags,
                        out,
                    )?;
                }
                set.row_count += 1;
                Ok(true)
            }
            Ok(RowPacket::Eof(status)) => {
                let (warning_count, server_status) = status.unwrap_or_default();
                set.eof_reached = true;
                conn.upsert_status.reset();
                conn.upsert_status.warning_count.set(warning_count);
                conn.upsert_status.server_status.set(server_status);
                conn.state.set(after_result(conn));
                Ok(false)
            }
            Err(e) => {
                if e.error_no != 0 {
                    conn.error_info
                        .set_client_error(e.error_no, &e.sqlstate, &e.error);
                    if let Some(stmt) = set.stmt.as_ref().and_then(Weak::upgrade) {
                        stmt.error_info
                            .set_client_error(e.error_no, &e.sqlstate, &e.error);
                    }
                }
                if conn.state.get() != ConnState::QuitSent {
                    conn.state.set(ConnState::Ready);
                }
                // So the next fetch is not an error.
                set.eof_reached = true;
                Err(Fail)
            }
        }
    }

    /// `mysqlnd_fetch_stmt_row_cursor`: asks the server for one row.
    fn fetch_stmt_row_cursor(
        &self,
        cx: &mut Cx,
        stmt: &StmtData,
        conn: &ConnData,
        out: Option<impl FnMut(usize, Value)>,
    ) -> Result<bool, Fail> {
        if stmt.state.get() < StmtState::UserFetching {
            conn.error_info.set_client_error(
                CR_COMMANDS_OUT_OF_SYNC,
                UNKNOWN_SQLSTATE,
                MYSQLND_OUT_OF_SYNC,
            );
            return Err(Fail);
        }
        stmt.error_info.reset();
        conn.error_info.reset();
        send_cursor_fetch_command(stmt, conn, cx, 1)?;
        stmt.upsert_status.reset();
        let mut diags = Diags::default();
        // PHP code that ran meanwhile can have freed the rows.
        let r = match &mut *self.data.borrow_mut() {
            Data::Unbuffered(set) => self.read_cursor_row(conn, stmt, set, &mut diags, out),
            _ => Err(Fail),
        };
        diags.raise(cx);
        conn.raise_tls_errors(cx);
        r
    }

    /// The answer to COM_STMT_FETCH: a row and an EOF packet, or only that.
    fn read_cursor_row(
        &self,
        conn: &ConnData,
        stmt: &StmtData,
        set: &mut Unbuffered,
        diags: &mut Diags,
        out: Option<impl FnMut(usize, Value)>,
    ) -> Result<bool, Fail> {
        let pool = &mut *self.memory_pool.borrow_mut();
        pool.clear();
        // `PACKET_READ(conn, row_packet)`: the packet keeps what a read does
        // not set.
        let read = |pool: &mut MemoryPool, set: &mut Unbuffered, diags: &mut Diags| {
            let r = wire::rowp_read(conn, pool, &mut set.header_size, true, diags);
            match r {
                Ok(RowPacket::Row(row)) => {
                    set.packet.0 = false;
                    Ok(Some(row))
                }
                Ok(RowPacket::Eof(status)) => {
                    set.packet.0 = true;
                    if let Some((warning_count, server_status)) = status {
                        (set.packet.1, set.packet.2) = (warning_count, server_status);
                    }
                    Ok(None)
                }
                Err(_) => Err(Fail),
            }
        };
        let first = read(pool, set, diags);
        let r = match first {
            Ok(Some(row)) => {
                if let Some(out) = out {
                    set.has_row = true;
                    let meta = self.meta.borrow();
                    let fields = meta.as_ref().map_or(&[][..], |m| &m.fields);
                    let lengths = &mut self.lengths.borrow_mut();
                    decode(conn, pool.row(row), fields, true, lengths, diags, out)?;
                }
                // One row was asked for, so this is the EOF packet.
                let r = read(pool, set, diags).map(|_| true);
                conn.stats.inc(STAT_ROWS_FETCHED_FROM_CLIENT_PS_CURSOR);
                set.row_count += 1;
                r
            }
            first => {
                set.eof_reached = set.packet.0;
                first.map(|_| false)
            }
        };
        for upsert in [&stmt.upsert_status, &conn.upsert_status] {
            upsert.warning_count.set(set.packet.1);
            upsert.server_status.set(set.packet.2);
        }
        r
    }

    /// `mysqlnd_res::use_result`.
    pub(super) fn use_result(&self, stmt: Option<&Rc<StmtData>>) {
        if let Some(conn) = &*self.conn.borrow() {
            conn.error_info.reset();
        }
        self.type_.set(if stmt.is_some() {
            ResType::PsUnbuf
        } else {
            ResType::Normal
        });
        *self.data.borrow_mut() = Data::Unbuffered(Unbuffered {
            stmt: stmt.map(Rc::downgrade),
            cursor: stmt.is_some_and(|s| s.cursor_exists.get()),
            _block: Block::emalloc(alloc::SIZEOF_PACKET_ROW),
            ..Unbuffered::default()
        });
    }

    /// The result of `mysqlnd_stmt::result_metadata`: columns without rows.
    pub(super) fn metadata_only(stmt: &Rc<StmtData>, meta: ResMetadata) -> Res {
        let res = result_init(stmt.field_count.get());
        *res.data.borrow_mut() = Data::Unbuffered(Unbuffered {
            stmt: Some(Rc::downgrade(stmt)),
            eof_reached: true,
            ..Unbuffered::default()
        });
        *res.meta.borrow_mut() = Some(meta);
        res
    }

    /// Reads all rows into a buffered set, `mysqlnd_result_buffered_init`
    /// and `mysqlnd_res::store_result_fetch_data`. The error is the set's.
    pub(super) fn store_rows(
        &self,
        cx: &mut Cx,
        conn: &ConnData,
        ps: bool,
    ) -> Result<(), wire::PacketError> {
        let mut diags = Diags::default();
        let r = self.store_result_fetch_data(conn, &mut diags, ps);
        diags.raise(cx);
        conn.raise_tls_errors(cx);
        let (row_buffers, _block) = r?;
        *self.data.borrow_mut() = Data::Buffered(Buffered {
            row_buffers,
            _block,
            current_row: 0,
        });
        Ok(())
    }

    /// `mysqlnd_res::store_result_fetch_data`. The error is the set's.
    fn store_result_fetch_data(
        &self,
        conn: &ConnData,
        diags: &mut Diags,
        binary_protocol: bool,
    ) -> Result<(Vec<RowBuffer>, Block), wire::PacketError> {
        let mut rows = Vec::new();
        let mut header_size = 0;
        let pool = &mut *self.memory_pool.borrow_mut();
        // The server sends as many rows as it likes: past the hard memory
        // limit get_chunk fails.
        let ret = mem::hard_limited(|| loop {
            match wire::rowp_read(conn, pool, &mut header_size, binary_protocol, diags) {
                Ok(RowPacket::Row(row)) => rows.push(row),
                Ok(RowPacket::Eof(status)) => {
                    let (warning_count, server_status) = status.unwrap_or_default();
                    conn.upsert_status.reset();
                    conn.upsert_status.warning_count.set(warning_count);
                    conn.upsert_status.server_status.set(server_status);
                    break Ok(());
                }
                Err(e) => {
                    // No result follows an error.
                    let status = conn.server_status() & !SERVER_MORE_RESULTS_EXISTS;
                    conn.upsert_status.server_status.set(status);
                    break Err(e);
                }
            }
        });
        conn.stats.inc_by(
            if binary_protocol {
                STAT_ROWS_BUFFERED_FROM_CLIENT_PS
            } else {
                STAT_ROWS_BUFFERED_FROM_CLIENT_NORMAL
            },
            rows.len() as u64,
        );
        rows.shrink_to_fit();
        let block = row_buffers_block(rows.len());
        conn.state.set(after_result(conn));
        ret.map(|()| (rows, block))
    }

    /// `mysqlnd_res::store_result`.
    pub(super) fn store_result(&self, cx: &mut Cx, conn: &Rc<ConnData>, ps: bool) -> Status {
        *self.conn.borrow_mut() = Some(conn.clone());
        self.type_
            .set(if ps { ResType::PsBuf } else { ResType::Normal });
        conn.state.set(ConnState::FetchingData);
        match self.store_rows(cx, conn, ps) {
            Ok(()) => {
                // As libmysql says for a SELECT.
                conn.upsert_status.affected_rows.set(self.num_rows());
                Ok(())
            }
            Err(e) => {
                conn.error_info
                    .set_client_error(e.error_no, &e.sqlstate, &e.error);
                Err(Fail)
            }
        }
    }

    /// `mysqlnd_res::skip_result`: reads the rest of an unbuffered result,
    /// so that the connection can be used again.
    pub(super) fn skip_result(&self, cx: &mut Cx) {
        let pending = matches!(&*self.data.borrow(), Data::Unbuffered(u) if !u.eof_reached);
        let conn = self.conn.borrow().clone();
        let Some(conn) = conn.filter(|_| pending) else {
            return;
        };
        conn.stats.inc(if self.is_ps() {
            STAT_FLUSHED_PS_SETS
        } else {
            STAT_FLUSHED_NORMAL_SETS
        });
        while self.skip_row(cx) == Ok(true) {
            conn.stats.inc(if self.is_ps() {
                STAT_ROWS_SKIPPED_PS
            } else {
                STAT_ROWS_SKIPPED_NORMAL
            });
        }
    }

    /// `mysqlnd_res::free_result`: the rows, the columns and the reference
    /// to the connection.
    pub(crate) fn free_result(&self, cx: &mut Cx, implicit: bool) {
        let stat = if implicit {
            STAT_FREE_RESULT_IMPLICIT
        } else {
            STAT_FREE_RESULT_EXPLICIT
        };
        let conn = self.conn.borrow().clone();
        match &conn {
            Some(c) => c.stats.inc(stat),
            None => statistics::inc_global(stat),
        }
        drop(conn);
        self.skip_result(cx);
        self.free_result_contents(cx);
    }

    /// `mysqlnd_res::free_result_buffers`: the rows and the columns.
    pub(super) fn free_result_buffers(&self) {
        *self.meta.borrow_mut() = None;
        *self.data.borrow_mut() = Data::None;
        self.memory_pool.borrow_mut().free();
    }

    /// `mysqlnd_res::free_result_contents`.
    pub(super) fn free_result_contents(&self, cx: &mut Cx) {
        self.free_result_buffers();
        let conn = self.conn.borrow_mut().take();
        if let Some(c) = conn {
            ConnData::free_reference(c, cx);
        }
    }

    /// `mysqlnd_res::data_seek`.
    pub(crate) fn data_seek(&self, row: u64) -> Status {
        match &mut *self.data.borrow_mut() {
            Data::Buffered(b) => {
                b.current_row = usize::try_from(row)
                    .unwrap_or(usize::MAX)
                    .min(b.row_buffers.len());
                Ok(())
            }
            _ => Err(Fail),
        }
    }

    /// `result->stored_data`: whether the result is buffered.
    pub(crate) fn is_buffered(&self) -> bool {
        matches!(&*self.data.borrow(), Data::Buffered(_))
    }

    /// `result->unbuf && !result->unbuf->eof_reached`.
    pub(crate) fn is_unbuffered_pending(&self) -> bool {
        matches!(&*self.data.borrow(), Data::Unbuffered(u) if !u.eof_reached)
    }

    /// `mysqlnd_res::num_rows`: an unbuffered result knows at its end.
    pub(crate) fn num_rows(&self) -> u64 {
        match &*self.data.borrow() {
            Data::Buffered(b) => b.row_buffers.len() as u64,
            Data::Unbuffered(u) if u.eof_reached => u.row_count,
            _ => 0,
        }
    }

    /// The columns; the borrow ends with the clone.
    pub(crate) fn fields(&self) -> Option<Rc<[Field]>> {
        self.meta.borrow().as_ref().map(|m| m.fields.clone())
    }

    /// The array of a row with NULL for each value: the keys are the same in
    /// every row, so they are put into a table once.
    fn row_template(&self, num: bool, fields: &[Field]) -> Rc<RowTemplate> {
        if let Some(t) = self.template.borrow().as_ref().filter(|t| t.num == num) {
            return t.clone();
        }
        let mut row = PhpArray::with_capacity_mixed(fields.len() * (1 + usize::from(num)));
        // (Looked up by hash: the server says how many columns there are.)
        let mut keys: FxHashMap<ArrayKey, usize> = FxHashMap::default();
        let mut add = |k: ArrayKey, unless_there: bool| {
            let new = keys.len();
            match keys.entry(k) {
                Entry::Occupied(at) => (!unless_there).then(|| *at.get()),
                Entry::Vacant(e) => {
                    row.insert(e.key().clone(), Value::Null);
                    Some(*e.insert(new))
                }
            }
        };
        let mut positions = Vec::with_capacity(fields.len());
        for (i, f) in fields.iter().enumerate() {
            // zend_hash_index_add: a column named like a number may have the
            // key already.
            let n = num.then(|| add(ArrayKey::Int(i as i64), true)).flatten();
            let k = match f.num_key {
                Some(n) => ArrayKey::Int(n),
                None => ArrayKey::Str(f.name.clone()),
            };
            positions.push((n, add(k, false).unwrap_or(0)));
        }
        let t = Rc::new(RowTemplate {
            num,
            row,
            positions,
        });
        *self.template.borrow_mut() = Some(t.clone());
        t
    }

    /// The next row as the properties of an object without its own:
    /// `Ok(None)` when there is none.
    pub(crate) fn fetch_props(&self, cx: &mut Cx) -> Result<Option<PropTable>, Fail> {
        if let Some(conn) = &*self.conn.borrow() {
            conn.error_info.reset();
        }
        let Some(fields) = self.fields() else {
            return Ok(None);
        };
        let template = {
            let t = &mut *self.props_template.borrow_mut();
            t.get_or_insert_with(|| {
                let mut props = PropTable::new();
                for f in &*fields {
                    props.insert(f.name.clone(), Value::Null);
                }
                let at = |f: &Field| props.get_index_of(&f.name).unwrap_or(0);
                let positions = fields.iter().map(at).collect();
                Rc::new((props, positions))
            })
            .clone()
        };
        let mut props = template.0.clone();
        let there = self.fetch_row(cx, |i, v| {
            if let Some((_, slot)) = props.get_index_mut(template.1[i]) {
                *slot = v;
            }
        })?;
        Ok(there.then_some(props))
    }

    /// `mysqlnd_res::fetch_into`: the next row as an array, NULL when there
    /// is none, false for an error.
    pub(crate) fn fetch_into(&self, cx: &mut Cx, flags: u32) -> Value {
        if let Some(conn) = &*self.conn.borrow() {
            conn.error_info.reset();
        }
        let Some(fields) = self.fields() else {
            return Value::Null;
        };
        if flags & MYSQLND_FETCH_ASSOC == 0 {
            let mut row = PhpArray::with_capacity(fields.len());
            return match self.fetch_row(cx, |_, v| row.push(v)) {
                Ok(true) => Value::Array(row),
                Ok(false) => Value::Null,
                Err(Fail) => Value::Bool(false),
            };
        }
        let template = self.row_template(flags & MYSQLND_FETCH_NUM != 0, &fields);
        let mut row = template.row.clone();
        let r = {
            let data = row.make_mut();
            self.fetch_row(cx, |i, v| {
                let mut set = |pos: usize, v| {
                    if let Some((_, slot)) = data.at_mut(pos) {
                        *slot = v;
                    }
                };
                let (num, assoc) = template.positions[i];
                if let Some(num) = num {
                    set(num, v.clone());
                }
                set(assoc, v);
            })
        };
        match r {
            Ok(true) => Value::Array(row),
            Ok(false) => Value::Null,
            Err(Fail) => Value::Bool(false),
        }
    }
}
