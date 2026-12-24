//! Port of mysqlnd_auth.c: the authentication exchange and its methods
//! (mysql_native_password, mysql_clear_password, sha256_password and
//! caching_sha2_password).

use super::alloc::MndStr;
use super::charset::{find_charset_name, find_charset_nr};
use super::connection::ConnData;
use super::enum_n_def::*;
use super::structs::*;
use super::wireprotocol::{self as wire, AuthSwitch, ERROR_MARKER};

const MYSQLND_OLD_PASSWD: &str = "mysqlnd cannot connect to MySQL 4.1+ using the old insecure authentication. Please use an administration tool to reset your password with the command SET PASSWORD = PASSWORD('your_existing_password'). This will store a new, and more secure, hash value in mysql.user. If this user is used in other scripts executed by PHP 5.2 or earlier you might need to remove the old-passwords flag from your my.cnf file";

/// The authentication plugins php registers, as `auth_plugin_<name>`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AuthPlugin {
    Native,
    Clear,
    CachingSha2,
    Sha256,
}

impl AuthPlugin {
    /// `mysqlnd_conn_data::fetch_auth_plugin_by_name`.
    fn by_name(name: &[u8]) -> Option<AuthPlugin> {
        Some(match name {
            b"mysql_native_password" => AuthPlugin::Native,
            b"mysql_clear_password" => AuthPlugin::Clear,
            b"caching_sha2_password" => AuthPlugin::CachingSha2,
            b"sha256_password" => AuthPlugin::Sha256,
            _ => return None,
        })
    }

    /// `methods.get_auth_data`: what answers the server's `plugin_data`. An
    /// error is in the connection's error info.
    fn get_auth_data(
        self,
        conn: &ConnData,
        cx: &mut Cx,
        passwd: &[u8],
        plugin_data: &[u8],
    ) -> Vec<u8> {
        match self {
            AuthPlugin::Native | AuthPlugin::CachingSha2 => {
                let Some(scramble) = plugin_data.first_chunk() else {
                    conn.error_info.set_client_error(
                        CR_MALFORMED_PACKET,
                        UNKNOWN_SQLSTATE,
                        "The server sent wrong length for scramble",
                    );
                    return Vec::new();
                };
                match self {
                    _ if passwd.is_empty() => Vec::new(),
                    AuthPlugin::Native => scramble_native(scramble, passwd).to_vec(),
                    _ => scramble_sha2(scramble, passwd).to_vec(),
                }
            }
            AuthPlugin::Clear => with_nul(passwd),
            AuthPlugin::Sha256 => {
                if conn.vio.borrow().ssl {
                    return with_nul(passwd);
                }
                match sha256_get_rsa_key(conn, cx, false) {
                    Some(key) => {
                        sha256_public_encrypt(conn, &key, passwd, plugin_data).unwrap_or_default()
                    }
                    None => Vec::new(),
                }
            }
        }
    }
}

fn with_nul(passwd: &[u8]) -> Vec<u8> {
    [passwd, b"\0"].concat()
}

/// `mysqlnd_run_authentication`: goes on for as long as the server switches
/// to another method.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_authentication(
    conn: &ConnData,
    cx: &mut Cx,
    user: &[u8],
    passwd: &[u8],
    db: &[u8],
    auth_plugin_data: Vec<u8>,
    auth_protocol: Option<Vec<u8>>,
    charset_no: u32,
    mysql_flags: u32,
    silent: bool,
    is_change_user: bool,
) -> Status {
    let mut first_call = true;
    let size = auth_plugin_data.len() + 1;
    let mut plugin_data = MndStr::pemalloc(auth_plugin_data, size, false);
    let default_protocol = || MYSQLND_DEFAULT_AUTH_PROTOCOL.into();
    let mut requested_protocol =
        MndStr::pestrdup(auth_protocol.unwrap_or_else(default_protocol), false);
    loop {
        let auth_plugin = AuthPlugin::by_name(&requested_protocol);
        if auth_plugin.is_none() {
            if !first_call {
                conn.error_info.set_client_error(
                    CR_NOT_IMPLEMENTED,
                    UNKNOWN_SQLSTATE,
                    [
                        b"The server requested authentication method unknown to the client [",
                        &*requested_protocol,
                        b"]",
                    ]
                    .concat(),
                );
                return Err(Fail);
            }
            requested_protocol = MndStr::pestrdup(default_protocol(), false);
        }
        *conn.authentication_plugin_data.borrow_mut() = Some(MndStr::pemalloc(
            &*plugin_data,
            plugin_data.len(),
            conn.persistent,
        ));
        let scrambled_data = auth_plugin.map_or_else(Vec::new, |p| {
            p.get_auth_data(conn, cx, passwd, &plugin_data)
        });
        if conn.error_info.has_error() {
            return Err(Fail);
        }
        let mut packet = wire::Auth {
            user,
            db,
            auth_data: &scrambled_data,
            auth_plugin_name: Some(&requested_protocol),
            ..wire::Auth::default()
        };
        if conn.server_capabilities.get() & CLIENT_CONNECT_ATTRS != 0 {
            packet.connect_attr = conn.options.borrow().connect_attr.clone();
        }
        let mut switch = None;
        let round = Round {
            first_call,
            auth_plugin,
            plugin_data: &plugin_data,
            passwd,
            switch: &mut switch,
        };
        let ret = if is_change_user {
            auth_change_user(conn, cx, packet, silent, round)
        } else {
            auth_handshake(conn, cx, packet, mysql_flags, charset_no, round)
        };
        first_call = false;
        if ret.is_ok() {
            let protocol = c_str(&requested_protocol);
            conn.options.borrow_mut().auth_protocol =
                Some(MndStr::pestrdup(protocol, conn.persistent));
            return Ok(());
        }
        match switch {
            Some(s) if !conn.error_info.has_error() => {
                requested_protocol = s.protocol;
                plugin_data = s.data;
            }
            _ => return Err(Fail),
        }
    }
}

/// `mysqlnd_connect_run_authentication`, with
/// `mysqlnd_switch_to_ssl_if_needed`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn connect_run_authentication(
    conn: &ConnData,
    cx: &mut Cx,
    user: &[u8],
    passwd: &[u8],
    db: &[u8],
    authentication_plugin_data: Vec<u8>,
    authentication_protocol: Option<Vec<u8>>,
    charset_no: u32,
    server_capabilities: u32,
    mysql_flags: u32,
) -> Status {
    let ssl_charset_no = option_charset(conn).unwrap_or(charset_no);
    super::commands::enable_ssl(conn, cx, mysql_flags, server_capabilities, ssl_charset_no)?;
    run_authentication(
        conn,
        cx,
        user,
        passwd,
        db,
        authentication_plugin_data,
        authentication_protocol,
        charset_no,
        mysql_flags,
        false,
        false,
    )
}

/// The number of the charset `MYSQL_SET_CHARSET_NAME` set.
fn option_charset(conn: &ConnData) -> Option<u32> {
    let options = conn.options.borrow();
    Some(find_charset_name(options.charset_name.as_ref()?)?.nr)
}

/// One round of the exchange.
struct Round<'a> {
    first_call: bool,
    auth_plugin: Option<AuthPlugin>,
    plugin_data: &'a [u8],
    passwd: &'a [u8],
    switch: &'a mut Option<AuthSwitch>,
}

/// The part `mysqlnd_auth_handshake` and `mysqlnd_auth_change_user` share:
/// the answer to a switch of the method.
fn change_auth_response(conn: &ConnData, cx: &mut Cx, auth_data: &[u8]) -> Status {
    wire::auth_data_write(conn, cx, auth_data).inspect_err(|_| {
        conn.state.set(ConnState::QuitSent);
        conn.error_info.set_client_error(
            CR_SERVER_GONE_ERROR,
            UNKNOWN_SQLSTATE,
            MYSQLND_SERVER_GONE,
        );
    })
}

/// `mysqlnd_auth_handshake`.
fn auth_handshake(
    conn: &ConnData,
    cx: &mut Cx,
    mut packet: wire::Auth,
    mysql_flags: u32,
    server_charset_no: u32,
    round: Round,
) -> Status {
    if !round.first_call {
        change_auth_response(conn, cx, packet.auth_data)?;
    } else {
        packet.client_flags = mysql_flags;
        packet.max_packet_size = conn.options.borrow().max_allowed_packet;
        packet.charset_no = option_charset(conn).unwrap_or(server_charset_no);
        packet.send_auth_data = true;
        let charset_no = packet.charset_no;
        wire::auth_write(conn, cx, &packet, false)?;
        conn.charset.set(find_charset_nr(charset_no));
    }
    handle_server_response(conn, cx, &round).map_err(|s| {
        *round.switch = s;
        Fail
    })?;
    let response = wire::auth_response_read(conn, cx)?;
    match response.response_code {
        0xFE => match &response.new_auth {
            // The old authentication with a new server.
            None => conn.error_info.set_client_error(
                CR_UNKNOWN_ERROR,
                UNKNOWN_SQLSTATE,
                MYSQLND_OLD_PASSWD,
            ),
            Some(new_auth) => *round.switch = Some(new_auth.copy()),
        },
        0xFF => {
            if let Some(e) = response.error {
                conn.error_info
                    .set_client_error(e.error_no, UNKNOWN_SQLSTATE, e.error);
            }
        }
        _ => {
            let message = response.message.as_ref();
            *conn.last_message.borrow_mut() = message.map(|m| MndStr::pestrndup(&**m, false));
            return Ok(());
        }
    }
    Err(Fail)
}

/// `mysqlnd_auth_change_user`.
fn auth_change_user(
    conn: &ConnData,
    cx: &mut Cx,
    mut packet: wire::Auth,
    silent: bool,
    round: Round,
) -> Status {
    let old_cs = conn.charset.get();
    let error_info = &conn.error_info;
    if !round.first_call {
        change_auth_response(conn, cx, packet.auth_data)?;
    } else {
        packet.is_change_user_packet = true;
        if conn.get_server_version() >= 50123 {
            packet.charset_no = old_cs.map_or(0, |c| c.nr);
        }
        wire::auth_write(conn, cx, &packet, silent).inspect_err(|_| {
            conn.state.set(ConnState::QuitSent);
            error_info.set_client_error(
                CR_SERVER_GONE_ERROR,
                UNKNOWN_SQLSTATE,
                MYSQLND_SERVER_GONE,
            );
        })?;
    }
    handle_server_response(conn, cx, &round).map_err(|s| {
        *round.switch = s;
        Fail
    })?;
    let read = wire::chg_user_read(conn, cx);
    let mut ret = read.as_ref().map(|_| ()).map_err(|f| *f);
    let response = read.unwrap_or_default();
    if response.failed {
        ret = Err(Fail);
    }
    // COPY_CLIENT_ERROR: a response without an error resets the info.
    match &response.error {
        Some(e) => error_info.set_client_error(e.error_no, &e.sqlstate, &e.error),
        None => error_info.reset(),
    }
    if response.response_code == 0xFE && !response.server_asked_323_auth {
        ret = Err(Fail);
        match &response.new_auth {
            None => {
                error_info.set_client_error(CR_UNKNOWN_ERROR, UNKNOWN_SQLSTATE, MYSQLND_OLD_PASSWD)
            }
            Some(new_auth) => *round.switch = Some(new_auth.copy()),
        }
    }
    let version = conn.get_server_version();
    if error_info.has_error() {
        ret = Err(Fail);
        // COM_CHANGE_USER is broken in 5.1 (bug #25371): one packet more.
        if version > 50113 && version < 50118 {
            let _ = wire::ok_read(conn, cx);
        }
    }
    if ret.is_ok() {
        *conn.last_message.borrow_mut() = None;
        conn.upsert_status.reset();
        if version < 50123 {
            // An old server does not take the charset with the command.
            return conn.set_charset(cx, old_cs.map_or("", |c| c.name).as_bytes());
        }
    } else if response.server_asked_323_auth {
        error_info.set_client_error(CR_UNKNOWN_ERROR, UNKNOWN_SQLSTATE, MYSQLND_OLD_PASSWD);
    }
    ret
}

/// `php_mysqlnd_scramble`.
fn scramble_native(scramble: &[u8; SCRAMBLE_LENGTH], password: &[u8]) -> [u8; 20] {
    use sha1::{Digest, Sha1};
    let hash1: [u8; 20] = Sha1::digest(password).into();
    let hash2: [u8; 20] = Sha1::digest(hash1).into();
    let mut out: [u8; 20] = Sha1::new()
        .chain_update(scramble)
        .chain_update(hash2)
        .finalize()
        .into();
    out.iter_mut().zip(hash1).for_each(|(a, b)| *a ^= b);
    out
}

/// `php_mysqlnd_scramble_sha2`.
fn scramble_sha2(scramble: &[u8; SCRAMBLE_LENGTH], password: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let hash1: [u8; 32] = Sha256::digest(password).into();
    let hash2: [u8; 32] = Sha256::digest(hash1).into();
    let mut out: [u8; 32] = Sha256::new()
        .chain_update(hash2)
        .chain_update(scramble)
        .finalize()
        .into();
    out.iter_mut().zip(hash1).for_each(|(a, b)| *a ^= b);
    out
}

/// `mysqlnd_sha256_public_encrypt` and `mysqlnd_caching_sha2_public_encrypt`:
/// the password with its NUL, xored with the 20 bytes of the nonce, as
/// RSA-OAEP. A nonce that is too short (the C reads past it) counts as
/// zeros.
fn sha256_public_encrypt(
    conn: &ConnData,
    pem: &[u8],
    passwd: &[u8],
    auth_plugin_data: &[u8],
) -> Option<Vec<u8>> {
    let mut xor_str = with_nul(passwd);
    for (i, b) in xor_str.iter_mut().enumerate() {
        *b ^= auth_plugin_data
            .get(i % SCRAMBLE_LENGTH)
            .copied()
            .unwrap_or(0);
    }
    let key = crate::ext::openssl::pkey::RsaPublicKey::from_pem(pem)?;
    if key.size() <= passwd.len() + 41 {
        conn.error_info.set_client_error(
            CR_UNKNOWN_ERROR,
            UNKNOWN_SQLSTATE,
            "password is too long",
        );
        return None;
    }
    key.encrypt_oaep(&xor_str)
}

/// `mysqlnd_sha256_get_rsa_key` and `mysqlnd_caching_sha2_get_key`: the
/// server's public key, from the file of the options or of the ini setting,
/// else from the server. The two plugins ask with another packet.
fn sha256_get_rsa_key(conn: &ConnData, cx: &mut Cx, caching_sha2: bool) -> Option<Vec<u8>> {
    let set = |f: Option<Vec<u8>>| f.filter(|f| !f.is_empty());
    let fname = set(conn
        .protocol_frame_codec
        .borrow()
        .sha256_server_public_key
        .as_deref()
        .map(<[u8]>::to_vec))
    .or_else(|| set(super::globals().sha256_server_public_key));
    if let Some(fname) = fname {
        return super::loaddata::read_file(cx, &fname);
    }
    let request = if caching_sha2 { b"\x02" } else { b"\x01" };
    let failed = |cx: &mut Cx, what: &str| {
        cx.error(
            crate::E_WARNING,
            format!("Error while {what}. PID={}", std::process::id()),
        );
        conn.state.set(ConnState::QuitSent);
    };
    if wire::auth_data_write(conn, cx, request).is_err() {
        failed(cx, "sending public key request packet");
        return None;
    }
    let key = wire::sha256_pk_request_response_read(conn, cx);
    if key.is_err() {
        failed(cx, "receiving public key");
    }
    key.ok().map(|k| k.to_vec())
}

/// `is_secure_transport`.
fn is_secure_transport(conn: &ConnData) -> bool {
    let vio = conn.vio.borrow();
    vio.ssl || vio.stream_label() == "unix_socket"
}

/// `methods.handle_server_response`, which only caching_sha2_password has:
/// `mysqlnd_caching_sha2_handle_server_response`. `Err` may name the method
/// the server switches to.
fn handle_server_response(
    conn: &ConnData,
    cx: &mut Cx,
    round: &Round,
) -> Result<(), Option<AuthSwitch>> {
    let passwd = round.passwd;
    if round.auth_plugin != Some(AuthPlugin::CachingSha2) || passwd.is_empty() {
        return Ok(());
    }
    let Ok(result) = wire::cached_sha2_result_read(conn, cx) else {
        return Ok(());
    };
    match result.response_code {
        // (0xFF and 0xFE may be the second byte too: no error, no method.)
        ERROR_MARKER => {
            let (no, error) = match &result.error {
                Some(e) => (e.error_no, &e.error[..]),
                None => (0, &b""[..]),
            };
            conn.error_info
                .set_client_error(no, UNKNOWN_SQLSTATE, error);
            return Err(None);
        }
        0xFE => return Err(result.new_auth),
        3 => {}
        4 => {
            let answer = if is_secure_transport(conn) {
                with_nul(passwd)
            } else {
                sha256_get_rsa_key(conn, cx, true)
                    .and_then(|key| sha256_public_encrypt(conn, &key, passwd, round.plugin_data))
                    .unwrap_or_default()
            };
            let _ = wire::auth_data_write(conn, cx, &answer);
        }
        // 2: the server sends a key, which was not asked for.
        code => conn.error_info.set_client_error(
            CR_NOT_IMPLEMENTED,
            UNKNOWN_SQLSTATE,
            format!("Unexpected server response while doing caching_sha2 auth: {code}"),
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn scrambles() {
        let nonce = *b"0123456789abcdefghij";
        // php: sha1(p) ^ sha1(nonce . sha1(sha1(p)))
        assert_eq!(hex(&scramble_native(&nonce, b"secret")), NATIVE);
        // php: sha256(p) ^ sha256(sha256(sha256(p)) . nonce)
        assert_eq!(hex(&scramble_sha2(&nonce, b"secret")), SHA2);
    }
    const NATIVE: &str = "f5cac3f3b3df2133feb57db682c71e6ed433a988";
    const SHA2: &str = "7e4adda2f2d5ef09b4147518becb0cee2939376203650a8c2bb2815959364bd0";
}
