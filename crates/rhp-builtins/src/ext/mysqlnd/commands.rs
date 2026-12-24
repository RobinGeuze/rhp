//! Port of mysqlnd_commands.c: one function per command of the protocol.

use super::auth;
use super::charset::{find_charset_nr, MYSQLND_UTF8_MB3_DEFAULT_ID, MYSQLND_UTF8_MB4_DEFAULT_ID};
use super::connection::ConnData;
use super::enum_n_def::*;
use super::structs::*;
use super::vio;
use super::wireprotocol::{self as wire, send_command, send_command_handle_response};

/// Sends a command and reads the packet that answers it.
fn run(
    conn: &ConnData,
    cx: &mut Cx,
    command: u8,
    arg: &[u8],
    ok: PacketType,
    silent: bool,
) -> Status {
    send_command(conn, cx, command, arg, silent)?;
    send_command_handle_response(conn, cx, ok, silent, command, true)
}

/// `mysqlnd_command::set_option`.
pub(crate) fn set_option(conn: &ConnData, cx: &mut Cx, option: ServerOption) -> Status {
    let arg = (option as u16).to_le_bytes();
    run(conn, cx, COM_SET_OPTION, &arg, PacketType::Eof, false)
}

/// `mysqlnd_command::debug`.
pub(crate) fn debug(conn: &ConnData, cx: &mut Cx) -> Status {
    run(conn, cx, COM_DEBUG, b"", PacketType::Eof, false)
}

/// `mysqlnd_command::init_db`. The server sends 0 affected rows, but
/// libmysql gives -1.
pub(crate) fn init_db(conn: &ConnData, cx: &mut Cx, db: &[u8]) -> Status {
    let ret = run(conn, cx, COM_INIT_DB, db, PacketType::Ok, false);
    conn.upsert_status.set_affected_rows_to_error();
    ret
}

/// `mysqlnd_command::ping`.
pub(crate) fn ping(conn: &ConnData, cx: &mut Cx) -> Status {
    let ret = run(conn, cx, COM_PING, b"", PacketType::Ok, true);
    conn.upsert_status.set_affected_rows_to_error();
    ret
}

/// `mysqlnd_command::statistics`.
pub(crate) fn statistics(conn: &ConnData, cx: &mut Cx) -> Result<Vec<u8>, Fail> {
    send_command(conn, cx, COM_STATISTICS, b"", false)?;
    wire::stats_read(conn, cx)
}

/// `mysqlnd_command::process_kill`.
pub(crate) fn process_kill(
    conn: &ConnData,
    cx: &mut Cx,
    process_id: u32,
    read_response: bool,
) -> Status {
    let arg = process_id.to_le_bytes();
    if read_response {
        let ret = run(conn, cx, COM_PROCESS_KILL, &arg, PacketType::Ok, false);
        conn.upsert_status.set_affected_rows_to_error();
        return ret;
    }
    send_command(conn, cx, COM_PROCESS_KILL, &arg, false)?;
    conn.state.set(ConnState::QuitSent);
    let _ = conn.send_close(cx);
    Ok(())
}

/// `mysqlnd_command::refresh`.
pub(crate) fn refresh(conn: &ConnData, cx: &mut Cx, options: u8) -> Status {
    run(conn, cx, COM_REFRESH, &[options], PacketType::Ok, false)
}

/// `mysqlnd_command::quit`.
pub(crate) fn quit(conn: &ConnData, cx: &mut Cx) -> Status {
    send_command(conn, cx, COM_QUIT, b"", true)
}

/// `mysqlnd_command::query`.
pub(crate) fn query(conn: &ConnData, cx: &mut Cx, query: &[u8]) -> Status {
    send_command(conn, cx, COM_QUERY, query, false)?;
    conn.state.set(ConnState::QuerySent);
    Ok(())
}

/// `mysqlnd_command::change_user`: only sends; the authentication reads the
/// answer.
pub(crate) fn change_user(conn: &ConnData, cx: &mut Cx, payload: &[u8], silent: bool) -> Status {
    send_command(conn, cx, COM_CHANGE_USER, payload, silent)
}

/// `mysqlnd_command::reap_result`.
pub(crate) fn reap_result(conn: &ConnData, cx: &mut Cx) -> Status {
    let state = conn.state.get();
    if state <= ConnState::Ready || state == ConnState::QuitSent {
        cx.warn("Connection not opened, clear or has been closed");
        return Err(Fail);
    }
    super::result::query_read_result_set_header(conn, cx)
}

/// `mysqlnd_command::stmt_prepare`.
#[allow(dead_code)] // for the port of mysqlnd_ps.c
pub(crate) fn stmt_prepare(conn: &ConnData, cx: &mut Cx, query: &[u8]) -> Status {
    send_command(conn, cx, COM_STMT_PREPARE, query, false)
}

/// `mysqlnd_command::stmt_execute`.
#[allow(dead_code)] // for the port of mysqlnd_ps.c
pub(crate) fn stmt_execute(conn: &ConnData, cx: &mut Cx, payload: &[u8]) -> Status {
    send_command(conn, cx, COM_STMT_EXECUTE, payload, false)
}

/// `mysqlnd_command::stmt_fetch`.
#[allow(dead_code)] // for the port of mysqlnd_ps.c
pub(crate) fn stmt_fetch(conn: &ConnData, cx: &mut Cx, payload: &[u8]) -> Status {
    send_command(conn, cx, COM_STMT_FETCH, payload, false)
}

/// `mysqlnd_command::stmt_reset`.
#[allow(dead_code)] // for the port of mysqlnd_ps.c
pub(crate) fn stmt_reset(conn: &ConnData, cx: &mut Cx, stmt_id: u32) -> Status {
    let arg = stmt_id.to_le_bytes();
    run(conn, cx, COM_STMT_RESET, &arg, PacketType::Ok, false)
}

/// `mysqlnd_command::stmt_send_long_data`: the server does not answer.
#[allow(dead_code)] // for the port of mysqlnd_ps.c
pub(crate) fn stmt_send_long_data(conn: &ConnData, cx: &mut Cx, payload: &[u8]) -> Status {
    send_command(conn, cx, COM_STMT_SEND_LONG_DATA, payload, false)
}

/// `mysqlnd_command::stmt_close`: the server does not answer.
#[allow(dead_code)] // for the port of mysqlnd_ps.c
pub(crate) fn stmt_close(conn: &ConnData, cx: &mut Cx, stmt_id: u32) -> Status {
    send_command(conn, cx, COM_STMT_CLOSE, &stmt_id.to_le_bytes(), false)
}

/// `mysqlnd_command::enable_ssl`: once `CLIENT_SSL` is asked for, there is
/// no way to go on without TLS.
pub(crate) fn enable_ssl(
    conn: &ConnData,
    cx: &mut Cx,
    client_capabilities: u32,
    server_capabilities: u32,
    charset_no: u32,
) -> Status {
    if client_capabilities & CLIENT_SSL == 0 {
        return Ok(());
    }
    let packet = wire::Auth {
        client_flags: client_capabilities,
        max_packet_size: MYSQLND_ASSEMBLED_PACKET_MAX_SIZE,
        charset_no,
        ..wire::Auth::default()
    };
    if server_capabilities & CLIENT_SSL == 0 || wire::auth_write(conn, cx, &packet, false).is_err()
    {
        conn.state.set(ConnState::QuitSent);
        let _ = conn.send_close(cx);
        conn.error_info.set_client_error(
            CR_SERVER_GONE_ERROR,
            UNKNOWN_SQLSTATE,
            MYSQLND_SERVER_GONE,
        );
        return Err(Fail);
    }
    let verify = if client_capabilities & CLIENT_SSL_VERIFY_SERVER_CERT != 0 {
        SslPeer::Verify
    } else if client_capabilities & CLIENT_SSL_DONT_VERIFY_SERVER_CERT != 0 {
        SslPeer::DontVerify
    } else {
        SslPeer::Default
    };
    let taken = {
        let mut v = conn.vio.borrow_mut();
        v.options.ssl_verify_peer = Some(verify);
        let opts = v.ssl_context();
        v.take_stream().map(|s| (s, opts))
    };
    let mut ok = false;
    if let Some((mut stream, opts)) = taken {
        ok = vio::enable_crypto(cx, &mut stream, &opts);
        let mut v = conn.vio.borrow_mut();
        v.put_stream(stream);
        if ok {
            v.ssl_enabled();
        }
    }
    if !ok {
        conn.state.set(ConnState::QuitSent);
        conn.error_info.set_client_error(
            CR_CONNECTION_ERROR,
            UNKNOWN_SQLSTATE,
            "Cannot connect to MySQL using SSL",
        );
        return Err(Fail);
    }
    Ok(())
}

/// `mysqlnd_command::handshake`.
pub(crate) fn handshake(
    conn: &ConnData,
    cx: &mut Cx,
    user: &[u8],
    passwd: &[u8],
    db: &[u8],
    mysql_flags: u32,
) -> Status {
    let r = greet_and_authenticate(conn, cx, user, passwd, db, mysql_flags);
    if r.is_err() {
        conn.server_capabilities.set(0);
    }
    r
}

fn greet_and_authenticate(
    conn: &ConnData,
    cx: &mut Cx,
    user: &[u8],
    passwd: &[u8],
    db: &[u8],
    mysql_flags: u32,
) -> Status {
    let greet = wire::greet_read(conn, cx).inspect_err(|_| {
        cx.warn(format!(
            "Error while reading greeting packet. PID={}",
            std::process::id()
        ));
    })?;
    if let Some(e) = greet.error.as_ref().filter(|e| e.error_no != 0) {
        conn.error_info
            .set_client_error(e.error_no, &e.sqlstate, &e.error);
        return Err(Fail);
    }
    if greet.pre41 {
        let version = &greet.server_version[..greet.server_version.len().min(32)];
        conn.error_info.set_client_error(
            CR_NOT_IMPLEMENTED,
            UNKNOWN_SQLSTATE,
            [
                b"Connecting to 3.22, 3.23 & 4.0 is not supported. Server is ",
                version,
            ]
            .concat(),
        );
        return Err(Fail);
    }
    conn.thread_id.set(u64::from(greet.thread_id));
    conn.protocol_version.set(u32::from(greet.protocol_version));
    *conn.server_version.borrow_mut() = Some(greet.server_version.clone());
    let mut charset_no = u32::from(greet.charset_no);
    let mut charset = find_charset_nr(charset_no);
    if charset.is_none() {
        charset_no = if conn.get_server_version() >= 50500 {
            MYSQLND_UTF8_MB4_DEFAULT_ID
        } else {
            MYSQLND_UTF8_MB3_DEFAULT_ID
        };
        charset = find_charset_nr(charset_no);
    }
    conn.greet_charset.set(charset);
    conn.server_capabilities.set(greet.server_capabilities);
    auth::connect_run_authentication(
        conn,
        cx,
        user,
        passwd,
        db,
        greet.authentication_plugin_data,
        greet.auth_protocol,
        charset_no,
        greet.server_capabilities,
        mysql_flags,
    )?;
    conn.upsert_status.reset();
    conn.upsert_status.server_status.set(greet.server_status);
    Ok(())
}
