//! Owners for libpq's pointers, which ext/pgsql and ext/pdo_pgsql share: a
//! connection with the notices it received, and a result.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;

use super::sys::{self, Oid, PGconn, PGresult};

/// `s` as a C string: it ends at its first NUL.
pub(crate) fn c_string(s: &[u8]) -> CString {
    let end = memchr::memchr(0, s).unwrap_or(s.len());
    CString::new(&s[..end]).expect("no NUL")
}

/// The bytes of a C string libpq returned, `None` for NULL.
///
/// # Safety
/// `s` is NULL or a C string that lives for `'a`.
pub(crate) unsafe fn c_bytes<'a>(s: *const c_char) -> Option<&'a [u8]> {
    (!s.is_null()).then(|| unsafe { CStr::from_ptr(s) }.to_bytes())
}

fn owned(s: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: libpq's strings live until the next call on their owner.
    unsafe { c_bytes(s) }.map(<[u8]>::to_vec)
}

/// Bytes libpq allocated, freed with PQfreemem.
///
/// # Safety
/// `p` is NULL or a block of `len` bytes from libpq.
unsafe fn take(p: *mut c_void, len: usize) -> Option<Vec<u8>> {
    if p.is_null() {
        return None;
    }
    let v = unsafe { std::slice::from_raw_parts(p.cast::<u8>(), len) }.to_vec();
    unsafe { sys::PQfreemem(p) };
    Some(v)
}

/// A connection. libpq calls the notice processor inside its own calls; the
/// messages are queued, and their owner hands them to PHP once the call has
/// returned, when a script may use (or close) the connection again.
/// Every libpq function takes the NULL a closed one is.
pub(crate) struct Conn {
    ptr: Cell<*mut PGconn>,
    /// Boxed, for libpq keeps its address.
    notices: Box<RefCell<VecDeque<Vec<u8>>>>,
}

unsafe extern "C" fn notice(queue: *mut c_void, message: *const c_char) {
    // SAFETY: the queue lives as long as the connection.
    let queue = unsafe { &*queue.cast::<RefCell<VecDeque<Vec<u8>>>>() };
    if let (Some(m), Ok(mut q)) = (unsafe { c_bytes(message) }, queue.try_borrow_mut()) {
        q.push_back(m.to_vec());
    }
}

impl Conn {
    /// `conn`, which this owns now.
    fn new(ptr: *mut PGconn) -> Conn {
        Conn {
            ptr: Cell::new(ptr),
            notices: Box::default(),
        }
    }

    /// PQconnectdb. ([`sys::open`] was called.)
    pub(crate) fn connect(conninfo: &[u8]) -> Conn {
        Conn::new(unsafe { sys::PQconnectdb(c_string(conninfo).as_ptr()) })
    }

    /// PQconnectStart
    pub(crate) fn connect_start(conninfo: &[u8]) -> Conn {
        Conn::new(unsafe { sys::PQconnectStart(c_string(conninfo).as_ptr()) })
    }

    /// The pointer, for the calls that have no method here.
    pub(crate) fn ptr(&self) -> *mut PGconn {
        self.ptr.get()
    }

    /// PQfinish
    pub(crate) fn finish(&self) {
        let conn = self.ptr.replace(ptr::null_mut());
        if !conn.is_null() {
            unsafe { sys::PQfinish(conn) };
        }
    }

    /// PQsetNoticeProcessor: from now on notices are queued.
    pub(crate) fn queue_notices(&self) {
        let queue: *const RefCell<_> = &*self.notices;
        unsafe {
            sys::PQsetNoticeProcessor(self.ptr(), Some(notice), queue.cast_mut().cast());
        }
    }

    /// The oldest notice nobody took.
    pub(crate) fn next_notice(&self) -> Option<Vec<u8>> {
        self.notices.borrow_mut().pop_front()
    }

    pub(crate) fn error_message(&self) -> Vec<u8> {
        owned(unsafe { sys::PQerrorMessage(self.ptr()) }).unwrap_or_default()
    }

    pub(crate) fn status(&self) -> c_int {
        unsafe { sys::PQstatus(self.ptr()) }
    }

    pub(crate) fn transaction_status(&self) -> c_int {
        unsafe { sys::PQtransactionStatus(self.ptr()) }
    }

    pub(crate) fn parameter_status(&self, name: &[u8]) -> Option<Vec<u8>> {
        owned(unsafe { sys::PQparameterStatus(self.ptr(), c_string(name).as_ptr()) })
    }

    pub(crate) fn reset(&self) {
        unsafe { sys::PQreset(self.ptr()) }
    }

    pub(crate) fn exec(&self, query: &[u8]) -> Res {
        Res(unsafe { sys::PQexec(self.ptr(), c_string(query).as_ptr()) })
    }

    pub(crate) fn exec_params(&self, query: &[u8], p: &Params) -> Res {
        let values = p.values();
        Res(unsafe {
            sys::PQexecParams(
                self.ptr(),
                c_string(query).as_ptr(),
                p.len(),
                p.types_ptr(),
                values.as_ptr(),
                p.ints_ptr(&p.lengths),
                p.ints_ptr(&p.formats),
                0,
            )
        })
    }

    pub(crate) fn prepare(&self, name: &[u8], query: &[u8], p: &Params) -> Res {
        Res(unsafe {
            sys::PQprepare(
                self.ptr(),
                c_string(name).as_ptr(),
                c_string(query).as_ptr(),
                p.len(),
                p.types_ptr(),
            )
        })
    }

    pub(crate) fn exec_prepared(&self, name: &[u8], p: &Params) -> Res {
        let values = p.values();
        Res(unsafe {
            sys::PQexecPrepared(
                self.ptr(),
                c_string(name).as_ptr(),
                p.len(),
                values.as_ptr(),
                p.ints_ptr(&p.lengths),
                p.ints_ptr(&p.formats),
                0,
            )
        })
    }

    pub(crate) fn close_prepared(&self, name: &[u8]) -> Res {
        Res(unsafe { sys::PQclosePrepared(self.ptr(), c_string(name).as_ptr()) })
    }

    pub(crate) fn close_portal(&self, name: &[u8]) -> Res {
        Res(unsafe { sys::PQclosePortal(self.ptr(), c_string(name).as_ptr()) })
    }

    pub(crate) fn send_query(&self, query: &[u8]) -> bool {
        unsafe { sys::PQsendQuery(self.ptr(), c_string(query).as_ptr()) != 0 }
    }

    pub(crate) fn send_query_params(&self, query: &[u8], p: &Params) -> bool {
        let values = p.values();
        unsafe {
            sys::PQsendQueryParams(
                self.ptr(),
                c_string(query).as_ptr(),
                p.len(),
                p.types_ptr(),
                values.as_ptr(),
                p.ints_ptr(&p.lengths),
                p.ints_ptr(&p.formats),
                0,
            ) != 0
        }
    }

    pub(crate) fn send_prepare(&self, name: &[u8], query: &[u8]) -> bool {
        unsafe {
            sys::PQsendPrepare(
                self.ptr(),
                c_string(name).as_ptr(),
                c_string(query).as_ptr(),
                0,
                ptr::null(),
            ) != 0
        }
    }

    pub(crate) fn send_query_prepared(&self, name: &[u8], p: &Params) -> bool {
        let values = p.values();
        unsafe {
            sys::PQsendQueryPrepared(
                self.ptr(),
                c_string(name).as_ptr(),
                p.len(),
                values.as_ptr(),
                p.ints_ptr(&p.lengths),
                p.ints_ptr(&p.formats),
                0,
            ) != 0
        }
    }

    /// PQgetResult: `None` is the end.
    pub(crate) fn get_result(&self) -> Option<Res> {
        let res = unsafe { sys::PQgetResult(self.ptr()) };
        (!res.is_null()).then_some(Res(res))
    }

    /// Reads the results until there is none; whether there was one. In a
    /// COPY, PQgetResult says so again and again (php does not get out of
    /// this loop then).
    pub(crate) fn drain(&self) -> bool {
        let mut any = false;
        while let Some(res) = self.get_result() {
            any = true;
            if Res::is_copy(res.status()) {
                break;
            }
        }
        any
    }

    pub(crate) fn consume_input(&self) -> bool {
        unsafe { sys::PQconsumeInput(self.ptr()) != 0 }
    }

    /// PQputCopyData
    pub(crate) fn put_copy_data(&self, data: &[u8]) -> c_int {
        let Ok(n) = c_int::try_from(data.len()) else {
            return -1;
        };
        unsafe { sys::PQputCopyData(self.ptr(), data.as_ptr().cast(), n) }
    }

    /// PQputCopyEnd
    pub(crate) fn put_copy_end(&self, error: Option<&[u8]>) -> c_int {
        let error = error.map(c_string);
        unsafe {
            sys::PQputCopyEnd(
                self.ptr(),
                error.as_ref().map_or(ptr::null(), |e| e.as_ptr()),
            )
        }
    }

    /// PQgetCopyData: a row, or its return value (-1 the end, -2 an error).
    pub(crate) fn get_copy_data(&self) -> Result<Vec<u8>, c_int> {
        let mut buf = ptr::null_mut();
        let n = unsafe { sys::PQgetCopyData(self.ptr(), &mut buf, 0) };
        if n <= 0 {
            return Err(n);
        }
        unsafe { take(buf.cast(), n as usize) }.ok_or(-2)
    }

    /// PQnotifies: the name, the process id and the payload.
    pub(crate) fn notifies(&self) -> Option<(Vec<u8>, c_int, Vec<u8>)> {
        let n = unsafe { sys::PQnotifies(self.ptr()) };
        if n.is_null() {
            return None;
        }
        // SAFETY: a PGnotify and its strings are one block of libpq's.
        let r = unsafe {
            (
                owned((*n).relname).unwrap_or_default(),
                (*n).be_pid,
                owned((*n).extra).unwrap_or_default(),
            )
        };
        unsafe { sys::PQfreemem(n.cast()) };
        Some(r)
    }

    /// PQescapeStringConn: the text (without quotes) and whether it failed.
    /// Without a connection, PQescapeString.
    pub(crate) fn escape_string(conn: Option<&Conn>, s: &[u8]) -> (Vec<u8>, bool) {
        let mut to = Vec::<u8>::with_capacity(s.len() * 2 + 1);
        let mut err = 0;
        let (from, to_ptr) = (s.as_ptr().cast(), to.as_mut_ptr().cast());
        // SAFETY: the C writes at most 2n + 1 bytes and says how many.
        unsafe {
            let n = match conn {
                Some(c) => sys::PQescapeStringConn(c.ptr(), to_ptr, from, s.len(), &mut err),
                None => sys::PQescapeString(to_ptr, from, s.len()),
            };
            to.set_len(n.min(s.len() * 2));
        }
        (to, err != 0)
    }

    /// PQescapeByteaConn. Without a connection, PQescapeBytea.
    pub(crate) fn escape_bytea(conn: Option<&Conn>, s: &[u8]) -> Option<Vec<u8>> {
        let mut len = 0;
        unsafe {
            let p = match conn {
                Some(c) => sys::PQescapeByteaConn(c.ptr(), s.as_ptr(), s.len(), &mut len),
                None => sys::PQescapeBytea(s.as_ptr(), s.len(), &mut len),
            };
            // (the length counts the NUL)
            take(p.cast(), len.saturating_sub(1))
        }
    }

    /// PQescapeIdentifier, or PQescapeLiteral.
    pub(crate) fn escape_quoted(&self, s: &[u8], identifier: bool) -> Option<Vec<u8>> {
        unsafe {
            let (conn, from) = (self.ptr(), s.as_ptr().cast());
            let p = if identifier {
                sys::PQescapeIdentifier(conn, from, s.len())
            } else {
                sys::PQescapeLiteral(conn, from, s.len())
            };
            let len = c_bytes(p).map_or(0, <[u8]>::len);
            take(p.cast(), len)
        }
    }
}

/// PQunescapeBytea
pub(crate) fn unescape_bytea(s: &[u8]) -> Option<Vec<u8>> {
    let mut len = 0;
    unsafe {
        let p = sys::PQunescapeBytea(c_string(s).as_ptr().cast(), &mut len);
        take(p.cast(), len)
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The parameters of a query.
#[derive(Default)]
pub(crate) struct Params {
    /// Text, or bytes when the format is 1; NULL for none.
    text: Vec<Option<Vec<u8>>>,
    lengths: Vec<c_int>,
    formats: Vec<c_int>,
    types: Vec<Oid>,
    /// All is text and the server finds the types: types, lengths and
    /// formats are not given to libpq at all.
    untyped: bool,
}

impl Params {
    pub(crate) fn untyped(mut self) -> Params {
        self.untyped = true;
        self
    }

    fn types_ptr(&self) -> *const Oid {
        if self.untyped {
            return ptr::null();
        }
        self.types.as_ptr()
    }

    /// Lengths or formats: php gives neither where it gives no types.
    fn ints_ptr(&self, ints: &[c_int]) -> *const c_int {
        if self.untyped {
            return ptr::null();
        }
        ints.as_ptr()
    }

    pub(crate) fn push(&mut self, value: Option<&[u8]>, format: c_int, ty: Oid) {
        // (A length libpq cannot take sends an empty value: its int is
        // negative in php.)
        self.lengths.push(
            value
                .and_then(|v| c_int::try_from(v.len()).ok())
                .unwrap_or(0),
        );
        // A value in text format ends at its NUL.
        self.text.push(value.map(|v| [v, b"\0"].concat()));
        self.formats.push(format);
        self.types.push(ty);
    }

    fn len(&self) -> c_int {
        self.text.len() as c_int
    }

    fn values(&self) -> Vec<*const c_char> {
        let ptr = |v: &Option<Vec<u8>>| v.as_ref().map_or(ptr::null(), |v| v.as_ptr().cast());
        self.text.iter().map(ptr).collect()
    }
}

/// A `PGresult`, which may be NULL: libpq answers for that as well (its
/// status is PGRES_FATAL_ERROR). It does not depend on its connection.
pub(crate) struct Res(*mut PGresult);

impl Res {
    pub(crate) fn is_null(&self) -> bool {
        self.0.is_null()
    }

    pub(crate) fn from_ptr(ptr: *mut PGresult) -> Res {
        Res(ptr)
    }

    /// The status of a connection that is in a COPY.
    pub(crate) fn is_copy(status: c_int) -> bool {
        matches!(
            status,
            sys::PGRES_COPY_OUT | sys::PGRES_COPY_IN | sys::PGRES_COPY_BOTH
        )
    }

    pub(crate) fn status(&self) -> c_int {
        unsafe { sys::PQresultStatus(self.0) }
    }

    pub(crate) fn error_message(&self) -> Vec<u8> {
        owned(unsafe { sys::PQresultErrorMessage(self.0) }).unwrap_or_default()
    }

    pub(crate) fn error_field(&self, code: c_int) -> Option<Vec<u8>> {
        owned(unsafe { sys::PQresultErrorField(self.0, code) })
    }

    /// `pdo_pgsql_sqlstate`
    pub(crate) fn sqlstate(&self) -> Option<String> {
        let state = self.error_field(sys::PG_DIAG_SQLSTATE)?;
        Some(rhp_values::text::lossless(&state).into_owned())
    }

    pub(crate) fn memory_size(&self) -> usize {
        unsafe { sys::PQresultMemorySize(self.0) }
    }

    pub(crate) fn ntuples(&self) -> c_int {
        unsafe { sys::PQntuples(self.0) }
    }

    pub(crate) fn nfields(&self) -> c_int {
        unsafe { sys::PQnfields(self.0) }
    }

    pub(crate) fn fname(&self, field: c_int) -> Option<&[u8]> {
        unsafe { c_bytes(sys::PQfname(self.0, field)) }
    }

    pub(crate) fn fnumber(&self, name: &[u8]) -> c_int {
        unsafe { sys::PQfnumber(self.0, c_string(name).as_ptr()) }
    }

    pub(crate) fn ftable(&self, field: c_int) -> Oid {
        unsafe { sys::PQftable(self.0, field) }
    }

    pub(crate) fn ftype(&self, field: c_int) -> Oid {
        unsafe { sys::PQftype(self.0, field) }
    }

    pub(crate) fn fsize(&self, field: c_int) -> c_int {
        unsafe { sys::PQfsize(self.0, field) }
    }

    pub(crate) fn fmod(&self, field: c_int) -> c_int {
        unsafe { sys::PQfmod(self.0, field) }
    }

    pub(crate) fn cmd_status(&self) -> Vec<u8> {
        owned(unsafe { sys::PQcmdStatus(self.0) }).unwrap_or_default()
    }

    /// `ZEND_ATOL(PQcmdTuples(res))`
    pub(crate) fn cmd_tuples(&self) -> i64 {
        owned(unsafe { sys::PQcmdTuples(self.0) }).map_or(0, |s| crate::c_atol(&s))
    }

    pub(crate) fn oid_value(&self) -> Oid {
        unsafe { sys::PQoidValue(self.0) }
    }

    fn has(&self, row: c_int, field: c_int) -> bool {
        (0..self.ntuples()).contains(&row) && (0..self.nfields()).contains(&field)
    }

    /// PQgetisnull, which a field that is not there is too.
    pub(crate) fn is_null_at(&self, row: c_int, field: c_int) -> bool {
        !self.has(row, field) || unsafe { sys::PQgetisnull(self.0, row, field) != 0 }
    }

    /// PQgetvalue with PQgetlength; empty for a null.
    pub(crate) fn value(&self, row: c_int, field: c_int) -> &[u8] {
        if self.is_null_at(row, field) {
            return b"";
        }
        // SAFETY: the field is there, and the result owns its value.
        unsafe {
            let p = sys::PQgetvalue(self.0, row, field);
            let len = sys::PQgetlength(self.0, row, field);
            if p.is_null() || len <= 0 {
                return b"";
            }
            std::slice::from_raw_parts(p, len as usize)
        }
    }
}

impl Drop for Res {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { sys::PQclear(self.0) };
        }
    }
}
