//! Port of mysqlnd_loaddata.c: LOAD DATA LOCAL INFILE. The server names the
//! file, so nothing is read unless the client allowed it.

use rhp_values::{Thrown, Value};

use super::alloc::{self, Block};
use super::connection::ConnData;
use super::enum_n_def::*;
use super::protocol_frame_codec::HEADER_SIZE;
use super::structs::*;
use super::wireprotocol::send_command_handle_response;
use crate::ext::standard::file::{builtin_http, open_stream};
use crate::ext::standard::http_fopen_wrapper;
use crate::ext::zlib::gz_stream::open_quietly;
use crate::host::NO_CONTEXT;
use crate::main::streams::userspace::ini_on;

/// `php_stream_open_wrapper(fname, "rb", REPORT_ERRORS)` and
/// `php_stream_copy_to_mem`.
pub(super) fn read_file(cx: &mut Cx, fname: &[u8]) -> Option<Vec<u8>> {
    let r = if !builtin_http(cx.host, fname) {
        open_stream(cx.host, cx.fname, fname, b"rb", &NO_CONTEXT, false)
    } else if !ini_on(cx.host, b"allow_url_fopen") {
        crate::url_refused(cx.host, cx.fname, fname, "allow_url_fopen").map(|()| None)
    } else {
        http_fopen_wrapper::open(cx.host, cx.fname, fname, b"rb", &Value::Null, false)
    };
    let stream = cx.hold(r)??;
    let mut out = Vec::new();
    while let Some(b) = cx.host.stream_read(&stream, 8192).filter(|b| !b.is_empty()) {
        out.extend_from_slice(&b);
    }
    cx.host.stream_close(&stream);
    Some(out)
}

/// `mysqlnd_local_infile_init`: the file as a stream, or the error.
fn local_infile_init(cx: &mut Cx, filename: &[u8]) -> Result<Value, (u32, Vec<u8>)> {
    if crate::main::fopen_wrappers::active() {
        let r = crate::main::fopen_wrappers::check(cx.host, cx.fname, filename, false);
        if cx.hold(r) != Some(true) {
            return Err((
                CR_UNKNOWN_ERROR,
                b"open_basedir restriction in effect. Unable to open file".to_vec(),
            ));
        }
    }
    // _php_stream_open_wrapper_ex
    let stream = if c_str(filename).is_empty() {
        cx.hold::<()>(Err(Thrown::error("ValueError", "Path must not be empty")));
        None
    } else {
        let r = open_quietly(cx.host, cx.fname, filename, b"r", &NO_CONTEXT);
        let opened = cx.hold(r).flatten();
        // What the wrappers say also without REPORT_ERRORS.
        let r = crate::flush_stream_diags(cx.host, cx.fname);
        cx.hold(r);
        opened
    };
    stream.ok_or_else(|| {
        (
            MYSQLND_EE_FILENOTFOUND,
            [
                b"Can't find file '",
                &filename[..filename.len().min(64)],
                b"'.",
            ]
            .concat(),
        )
    })
}

/// The checks before the file is touched: what forbids to send it.
fn refused(conn: &ConnData, cx: &mut Cx, filename: &[u8]) -> Option<&'static str> {
    let (enabled, dir) = {
        let options = conn.options.borrow();
        (
            options.flags & CLIENT_LOCAL_FILES != 0,
            options
                .local_infile_directory
                .as_deref()
                .map(<[u8]>::to_vec),
        )
    };
    let Some(dir) = dir else {
        return (!enabled).then_some("LOAD DATA LOCAL INFILE is forbidden, check related settings like mysqli.allow_local_infile|mysqli.local_infile_directory or Pdo\\Mysql::ATTR_LOCAL_INFILE|Pdo\\Mysql::ATTR_LOCAL_INFILE_DIRECTORY");
    };
    let r = crate::ext::standard::dir::can_open(cx.host, cx.fname, &dir);
    if cx.hold(r) != Some(true) {
        return Some("cannot open local_infile_directory");
    }
    // The directory only counts when local_infile is off.
    if !enabled && !crate::main::fopen_wrappers::check_specific(&dir, filename) {
        return Some("LOAD DATA LOCAL INFILE DIRECTORY restriction in effect. Unable to open file");
    }
    None
}

/// `mysqlnd_handle_local_infile`: sends the file. `Err(true)` is the C's
/// `is_warning`: the connection can go on.
pub(super) fn handle_local_infile(
    conn: &ConnData,
    cx: &mut Cx,
    filename: &[u8],
) -> Result<(), bool> {
    let filename = c_str(filename);
    let set = |no: u32, e: &[u8]| conn.error_info.set_client_error(no, UNKNOWN_SQLSTATE, e);
    let mut is_warning = false;
    let mut result = Err(Fail);
    let mut empty_packet = [0; HEADER_SIZE];
    // The buffer and what the reader knows.
    let mut blocks = <[Block; 2]>::default();
    let mut file = None;
    if let Some(e) = refused(conn, cx, filename) {
        set(CR_LOAD_DATA_LOCAL_INFILE_REJECTED, e.as_bytes());
        // An empty packet ends the file that is not sent.
        let _ = conn.send(cx, &mut empty_packet);
        is_warning = true;
    } else {
        blocks = [
            Block::ecalloc(BUFLEN),
            Block::ecalloc(alloc::SIZEOF_INFILE_INFO),
        ];
        match local_infile_init(cx, filename) {
            Err((no, e)) => {
                is_warning = true;
                set(no, &e);
                let _ = conn.send(cx, &mut empty_packet);
            }
            Ok(stream) => {
                result = send_file(conn, cx, &stream, &mut is_warning);
                file = Some(stream);
            }
        }
    }
    // The server answers, whatever it got.
    if send_command_handle_response(conn, cx, PacketType::Ok, false, COM_QUERY, false).is_err() {
        result = Err(Fail);
    }
    if let Some(stream) = file {
        cx.host.stream_close(&stream);
    }
    drop(blocks);
    result.map_err(|_| is_warning)
}

/// How much of the file goes into a packet, with its header.
const BUFLEN: usize = 4096;

fn send_file(conn: &ConnData, cx: &mut Cx, stream: &Value, is_warning: &mut bool) -> Status {
    let lost = |_: &Fail| {
        conn.error_info.set_client_error(
            CR_SERVER_LOST,
            UNKNOWN_SQLSTATE,
            "Lost connection to MySQL server during LOAD DATA of a local file",
        )
    };
    let mut buffer = Vec::with_capacity(BUFLEN);
    let failed = loop {
        let Some(b) = cx.host.stream_read(stream, (BUFLEN - HEADER_SIZE) as i64) else {
            break true;
        };
        if b.is_empty() {
            break false;
        }
        buffer.clear();
        buffer.extend_from_slice(&[0; HEADER_SIZE]);
        buffer.extend_from_slice(&b);
        conn.send(cx, &mut buffer).inspect_err(lost)?;
    };
    conn.send(cx, &mut [0; HEADER_SIZE]).inspect_err(lost)?;
    if failed {
        *is_warning = true;
        conn.error_info
            .set_client_error(CR_UNKNOWN_ERROR, UNKNOWN_SQLSTATE, "Error reading file");
        return Err(Fail);
    }
    Ok(())
}
