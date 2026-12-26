//! Port of mysqlnd_wireprotocol.c: the packets.
//!
//! A server is not trusted. Every reader works on a [`Reader`] that knows
//! where the packet ends in the command buffer, checks what the C checks in
//! the C's order, and names the C's source line in the warning
//! (`BAIL_IF_NOT_ENOUGH_DATA`). The readers do no I/O and raise nothing, so
//! they are tested with made-up packets.

use rhp_values::{mem, PhpArray, PhpStr, Value};

use super::alloc::{self, Block, MndStr};
use super::connection::ConnData;
use super::enum_n_def::*;
use super::protocol_frame_codec::{uint3korr, Pfc, HEADER_SIZE};
use super::ps_codec::{perm_bind, ps_fetch, ps_fetch_from_1_to_8_bytes, PhpType};
use super::statistics::Stats;
use super::structs::*;
use super::tables::*;
use super::vio::Vio;

pub(crate) const MYSQLND_NULL_LENGTH: u64 = u64::MAX;
/// Used in mysqlnd_wireprotocol.c for a length that does not fit the packet.
pub(crate) const MYSQLND_INVALID_NET_FIELD_LENGTH: u64 = u64::MAX - 1;
pub(super) const ERROR_MARKER: u8 = 0xFF;
const EODATA_MARKER: u8 = 0xFE;
const MARIADB_RPL_VERSION_HACK: &[u8] = b"5.5.5-";

/// `packet_type_to_statistic_byte_count`; the types the C's table does not
/// name are 0, `STAT_BYTES_SENT`, there and so here.
fn packet_type_to_statistic_byte_count(t: PacketType) -> usize {
    match t {
        PacketType::Greet | PacketType::Ok => STAT_LAST,
        PacketType::AuthResp => STAT_BYTES_RECEIVED_OK,
        PacketType::Eof => STAT_BYTES_RECEIVED_RSET_HEADER,
        PacketType::RsetHeader => STAT_BYTES_RECEIVED_RSET_ROW,
        PacketType::RsetFld => STAT_BYTES_RECEIVED_PREPARE_RESPONSE,
        PacketType::Row => STAT_BYTES_RECEIVED_CHANGE_USER,
        _ => 0,
    }
}

/// `packet_type_to_statistic_packet_count`, likewise.
fn packet_type_to_statistic_packet_count(t: PacketType) -> usize {
    match t {
        PacketType::Greet | PacketType::Ok => STAT_LAST,
        PacketType::AuthResp => STAT_PACKETS_RECEIVED_OK,
        PacketType::Eof => STAT_PACKETS_RECEIVED_RSET_HEADER,
        PacketType::RsetHeader => STAT_PACKETS_RECEIVED_RSET_ROW,
        PacketType::RsetFld => STAT_PACKETS_RECEIVED_PREPARE_RESPONSE,
        PacketType::Row => STAT_PACKETS_RECEIVED_CHANGE_USER,
        _ => 0,
    }
}

fn uint2korr(b: &[u8]) -> u32 {
    u32::from(b[0]) | u32::from(b[1]) << 8
}

fn uint4korr(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// The head of a length: its value (or that it takes 8 bytes) and how many
/// bytes it takes. `None`: the packet ends before.
fn net_length(b: &[u8]) -> Option<(u64, usize)> {
    let r = match *b.first()? {
        n @ 0..=250 => (u64::from(n), 1),
        251 => (MYSQLND_NULL_LENGTH, 1),
        252 => (u64::from(uint2korr(b.get(1..3)?)), 3),
        253 => (uint3korr(b.get(1..4)?) as u64, 4),
        _ => (u64::from_le_bytes(b.get(1..9)?.try_into().ok()?), 9),
    };
    Some(r)
}

/// `php_mysqlnd_net_field_length`: the length at `p`, which moves behind it.
/// Of an 8-byte length only the lower half is used.
pub(crate) fn net_field_length(b: &[u8], p: &mut usize) -> u64 {
    match b.get(*p..).and_then(net_length) {
        Some((n, size)) => {
            *p += size;
            if size == 9 {
                n & 0xFFFF_FFFF
            } else {
                n
            }
        }
        None => MYSQLND_INVALID_NET_FIELD_LENGTH,
    }
}

/// `php_mysqlnd_net_field_length_ll`.
fn net_field_length_ll(b: &[u8], p: &mut usize) -> Option<u64> {
    let (n, size) = net_length(b.get(*p..)?)?;
    *p += size;
    Some(n)
}

/// `php_mysqlnd_net_store_length`.
pub(crate) fn net_store_length(out: &mut Vec<u8>, length: u64) {
    let b = length.to_le_bytes();
    match length {
        0..=250 => out.push(b[0]),
        251..=0xFFFF => {
            out.push(252);
            out.extend_from_slice(&b[..2]);
        }
        0x1_0000..=0xFF_FFFF => {
            out.push(253);
            out.extend_from_slice(&b[..3]);
        }
        _ => {
            out.push(254);
            out.extend_from_slice(&b);
        }
    }
}

/// `php_mysqlnd_net_store_length_size`.
pub(crate) fn net_store_length_size(length: u64) -> usize {
    match length {
        0..=250 => 1,
        251..=0xFFFF => 3,
        0x1_0000..=0xFF_FFFF => 4,
        _ => 9,
    }
}

/// The error a packet carries.
#[derive(Clone)]
pub(crate) struct PacketError {
    pub(crate) error: Vec<u8>,
    pub(crate) sqlstate: [u8; MYSQLND_SQLSTATE_LENGTH],
    pub(crate) error_no: u32,
}

/// `php_mysqlnd_read_error_from_line`: `buf` is what follows the marker.
pub(crate) fn read_error_from_line(buf: &[u8]) -> PacketError {
    let mut e = PacketError {
        error: Vec::new(),
        sqlstate: *UNKNOWN_SQLSTATE,
        error_no: CR_UNKNOWN_ERROR,
    };
    if buf.len() > 2 {
        e.error_no = uint2korr(buf);
        let mut rest = &buf[2..];
        if rest[0] == b'#' {
            match rest[1..].split_first_chunk() {
                Some((sqlstate, r)) => {
                    e.sqlstate = *sqlstate;
                    rest = r;
                }
                None => return e,
            }
        }
        e.error = c_str(&rest[..rest.len().min(MYSQLND_ERRMSG_SIZE)]).to_vec();
    }
    e
}

/// Why a packet was refused.
enum Bad {
    /// `BAIL_PREMATURE_END`: the C's line.
    Premature(u32),
    /// After a warning that is in the diagnostics, or silently.
    Fail,
}

/// A packet at the start of the command buffer.
struct Reader<'a> {
    /// The whole buffer: what is behind the packet is there to read in the C.
    buf: &'a [u8],
    size: usize,
    p: usize,
    diags: &'a mut Diags,
}

impl<'a> Reader<'a> {
    /// `BAIL_IF_NOT_ENOUGH_DATA_EX(n)`.
    fn need(&self, n: usize, line: u32) -> Result<(), Bad> {
        if self.p + n > self.size {
            return Err(Bad::Premature(line));
        }
        Ok(())
    }

    fn packet(&self) -> &'a [u8] {
        &self.buf[..self.size]
    }

    /// What is left of the packet.
    fn rest(&self) -> &'a [u8] {
        self.packet().get(self.p..).unwrap_or_default()
    }

    /// The next `n` bytes, which [`Reader::need`] checked.
    fn take(&mut self, n: usize) -> Result<&'a [u8], Bad> {
        let r = self.rest().get(..n).ok_or(Bad::Fail)?;
        self.p += n;
        Ok(r)
    }

    fn u8(&mut self) -> Result<u8, Bad> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u32, Bad> {
        Ok(uint2korr(self.take(2)?))
    }

    fn u32(&mut self) -> Result<u32, Bad> {
        Ok(uint4korr(self.take(4)?))
    }

    fn field_length(&mut self) -> u64 {
        net_field_length(self.packet(), &mut self.p)
    }

    fn field_length_ll(&mut self, line: u32) -> Result<u64, Bad> {
        net_field_length_ll(self.packet(), &mut self.p).ok_or(Bad::Premature(line))
    }

    /// `php_mysqlnd_read_error_from_line(p, header.size - 1, ...)`: `p` is
    /// behind the marker.
    fn error(&self) -> PacketError {
        read_error_from_line(self.rest())
    }

    /// A plugin's name, which has to end with a NUL, and its data.
    fn auth_switch(&mut self, line: u32) -> Result<AuthSwitch, Bad> {
        let rest = self.rest();
        let n = memchr::memchr(0, rest).ok_or(Bad::Premature(line))?;
        Ok(AuthSwitch {
            protocol: MndStr::pestrndup(&rest[..n], false),
            data: AuthSwitch::plugin_data(&rest[n + 1..]),
        })
    }
}

/// `mysqlnd_read_header`.
fn read_header(
    pfc: &mut Pfc,
    vio: &mut Vio,
    stats: &Stats,
    error_info: &ErrorInfo,
    diags: &mut Diags,
) -> Result<PacketHeader, Fail> {
    let mut buffer = [0; HEADER_SIZE];
    pfc.receive(vio, &mut buffer, stats, diags)?;
    let header = PacketHeader {
        size: uint3korr(&buffer),
        packet_no: buffer[3],
    };
    stats.inc_by(STAT_PROTOCOL_OVERHEAD_IN, HEADER_SIZE as u64);
    stats.inc(STAT_PACKETS_RECEIVED);
    if pfc.compressed || pfc.packet_no == header.packet_no {
        // Rounds at 255: the server's simple flow control.
        pfc.packet_no = pfc.packet_no.wrapping_add(1);
        return Ok(header);
    }
    // An error may come out of order, when the server ends an idle
    // connection: https://dev.mysql.com/worklog/task/?id=12999
    if header.size > 0 {
        let mut buf = vec![0; header.size];
        let _block = Block::emalloc(header.size);
        if pfc.receive(vio, &mut buf, stats, diags).is_ok() && buf[0] == ERROR_MARKER {
            let e = read_error_from_line(&buf[1..]);
            error_info.set(e.error_no, &e.sqlstate, &e.error);
            return Err(Fail);
        }
    }
    diags.error(format!(
        "Packets out of order. Expected {} received {}. Packet size={}",
        pfc.packet_no, header.packet_no, header.size
    ));
    Err(Fail)
}

/// Where the reading of a packet stopped.
enum ReadFail {
    Header,
    BufferSize,
    Body,
    Parse,
}

/// `mysqlnd_read_packet_header_and_body`, into the command buffer. What a
/// failure does to the connection is [`read_failed`]'s, after the warnings.
fn read_packet_header_and_body(
    conn: &ConnData,
    packet_type: PacketType,
    diags: &mut Diags,
) -> Result<PacketHeader, ReadFail> {
    let pfc = &mut *conn.protocol_frame_codec.borrow_mut();
    let vio = &mut *conn.vio.borrow_mut();
    let (stats, error_info) = (&conn.stats, &conn.error_info);
    let header = read_header(pfc, vio, stats, error_info, diags).map_err(|_| ReadFail::Header)?;
    if pfc.cmd_buffer.len() < header.size {
        return Err(ReadFail::BufferSize);
    }
    let mut buf = std::mem::take(&mut pfc.cmd_buffer);
    let r = pfc.receive(vio, &mut buf[..header.size], stats, diags);
    pfc.cmd_buffer = buf;
    r.map_err(|_| ReadFail::Body)?;
    stats.inc_by(
        packet_type_to_statistic_byte_count(packet_type),
        (HEADER_SIZE + header.size) as u64,
    );
    stats.inc(packet_type_to_statistic_packet_count(packet_type));
    Ok(header)
}

/// The state and the error after a failure. An error handler that ran for its
/// warning may have used the connection before.
fn read_failed(conn: &ConnData, fail: ReadFail) -> Fail {
    let error_info = &conn.error_info;
    match fail {
        ReadFail::Header | ReadFail::Body => {
            conn.state.set(ConnState::QuitSent);
            if matches!(fail, ReadFail::Body) || !error_info.has_error() {
                error_info.set_client_error(
                    CR_SERVER_GONE_ERROR,
                    UNKNOWN_SQLSTATE,
                    MYSQLND_SERVER_GONE,
                );
            }
        }
        ReadFail::BufferSize => error_info.set_client_error(
            CR_INVALID_BUFFER_USE,
            UNKNOWN_SQLSTATE,
            "Packet buffer wasn't big enough; as a workaround consider increasing value of net_cmd_buffer_size",
        ),
        ReadFail::Parse => {}
    }
    Fail
}

/// `PACKET_READ`: reads a packet, parses it, and raises the warnings of both.
fn read_packet<T>(
    conn: &ConnData,
    cx: &mut Cx,
    packet_type: PacketType,
    name: &str,
    parse: impl FnOnce(&mut Reader) -> Result<T, Bad>,
) -> Result<T, Fail> {
    let mut diags = Diags::default();
    let r = read_packet_header_and_body(conn, packet_type, &mut diags).and_then(|header| {
        let pfc = conn.protocol_frame_codec.borrow();
        parse_packet(&pfc.cmd_buffer, header.size, name, &mut diags, parse)
            .map_err(|_| ReadFail::Parse)
    });
    diags.raise(cx);
    conn.raise_tls_errors(cx);
    r.map_err(|fail| read_failed(conn, fail))
}

fn parse_packet<T>(
    buf: &[u8],
    size: usize,
    name: &str,
    diags: &mut Diags,
    parse: impl FnOnce(&mut Reader) -> Result<T, Bad>,
) -> Result<T, Fail> {
    let mut r = Reader {
        buf,
        size,
        p: 0,
        diags,
    };
    parse(&mut r).map_err(|bad| {
        if let Bad::Premature(line) = bad {
            premature(diags, line, name);
        }
        Fail
    })
}

fn premature(diags: &mut Diags, line: u32, name: &str) {
    diags.docref(format!(
        "Premature end of data (mysqlnd_wireprotocol.c:{line})"
    ));
    diags.docref(format!("{name} packet shorter than expected"));
}

/// What a server names when it asks for another authentication method.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct AuthSwitch {
    pub(crate) protocol: MndStr,
    pub(crate) data: MndStr,
}

impl AuthSwitch {
    /// Without data the C allocates nothing.
    fn plugin_data(data: &[u8]) -> MndStr {
        if data.is_empty() {
            return MndStr::default();
        }
        MndStr::pemalloc(data, data.len(), false)
    }

    /// The callers of the packets take copies.
    pub(crate) fn copy(&self) -> AuthSwitch {
        AuthSwitch {
            protocol: MndStr::pestrndup(&*self.protocol, false),
            data: AuthSwitch::plugin_data(&self.data),
        }
    }
}

/// `MYSQLND_PACKET_GREET`.
#[derive(Default)]
pub(crate) struct Greet {
    pub(crate) protocol_version: u8,
    pub(crate) server_version: Vec<u8>,
    pub(crate) thread_id: u32,
    pub(crate) authentication_plugin_data: Vec<u8>,
    pub(crate) server_capabilities: u32,
    pub(crate) charset_no: u8,
    pub(crate) server_status: u32,
    pub(crate) pre41: bool,
    pub(crate) error: Option<PacketError>,
    pub(crate) auth_protocol: Option<Vec<u8>>,
}

/// `php_mysqlnd_greet_read`.
fn parse_greet(r: &mut Reader) -> Result<Greet, Bad> {
    let mut packet = Greet::default();
    r.need(1, 400)?;
    packet.protocol_version = r.u8()?;
    r.need(1, 407)?;
    if packet.protocol_version == ERROR_MARKER {
        let mut e = r.error();
        // The greeting has no sqlstate (bug #26426). This is probably "Too
        // many connections".
        if e.error_no == 1040 {
            e.sqlstate = *b"08004";
        }
        packet.error = Some(e);
        return Ok(packet);
    }
    // MariaDB puts a version that never was in front of its own.
    if r.rest().starts_with(MARIADB_RPL_VERSION_HACK) {
        r.p += MARIADB_RPL_VERSION_HACK.len();
    }
    let rest = r.rest();
    let n = memchr::memchr(0, rest).ok_or(Bad::Premature(434))?;
    packet.server_version = rest[..n].to_vec();
    r.p += n + 1;
    r.need(4 + SCRAMBLE_LENGTH_323 + 1 + 2 + 1 + 2 + 13, 439)?;
    packet.thread_id = r.u32()?;
    let mut scramble = [0; SCRAMBLE_LENGTH];
    scramble[..SCRAMBLE_LENGTH_323].copy_from_slice(r.take(SCRAMBLE_LENGTH_323)?);
    r.p += 1;
    packet.server_capabilities = r.u16()?;
    packet.charset_no = r.u8()?;
    packet.server_status = r.u16()?;
    let pad = r.take(13)?;
    if r.p < r.size {
        // The scramble comes in two parts.
        let n = SCRAMBLE_LENGTH - SCRAMBLE_LENGTH_323;
        r.need(n, 466)?;
        scramble[SCRAMBLE_LENGTH_323..].copy_from_slice(r.take(n)?);
        // The NUL behind it is the last byte of the packet until 5.1.
        r.p += 1;
    } else {
        packet.pre41 = true;
    }
    packet.authentication_plugin_data = scramble.to_vec();
    if r.p < r.size {
        // 5.5: 16 more bits of capabilities, and the scramble's length.
        r.p -= 1;
        packet.server_capabilities |= uint2korr(pad) << 16;
        let l = usize::from(pad[2]);
        if l > SCRAMBLE_LENGTH {
            r.need(l - SCRAMBLE_LENGTH, 486)?;
            let more = r.take(l - SCRAMBLE_LENGTH)?;
            packet.authentication_plugin_data.extend_from_slice(more);
        } else {
            packet.authentication_plugin_data.truncate(l);
        }
    }
    if packet.server_capabilities & CLIENT_PLUGIN_AUTH != 0 {
        r.need(1, 503)?;
        packet.auth_protocol = Some(c_str(r.rest()).to_vec());
    }
    Ok(packet)
}

pub(crate) fn greet_read(conn: &ConnData, cx: &mut Cx) -> Result<Greet, Fail> {
    read_packet(conn, cx, PacketType::Greet, "GREET", parse_greet)
}

/// `MYSQLND_PACKET_AUTH`.
#[derive(Default)]
pub(crate) struct Auth<'a> {
    pub(crate) client_flags: u32,
    pub(crate) max_packet_size: u32,
    pub(crate) charset_no: u32,
    pub(crate) user: &'a [u8],
    pub(crate) auth_data: &'a [u8],
    pub(crate) db: &'a [u8],
    pub(crate) auth_plugin_name: Option<&'a [u8]>,
    /// Here to save a packet.
    pub(crate) send_auth_data: bool,
    pub(crate) is_change_user_packet: bool,
    pub(crate) connect_attr: Option<PhpArray>,
}

const AUTH_WRITE_BUFFER_LEN: usize = HEADER_SIZE
    + MYSQLND_MAX_ALLOWED_USER_LEN
    + SCRAMBLE_LENGTH
    + MYSQLND_MAX_ALLOWED_DB_LEN
    + 1
    + 4096;

/// The first part of `php_mysqlnd_auth_write`: the packet, with the room for
/// a header in front. `Err(true)`: the authentication data is too long.
fn auth_packet(packet: &Auth) -> Result<Vec<u8>, bool> {
    let mut b = Vec::with_capacity(AUTH_WRITE_BUFFER_LEN);
    b.extend_from_slice(&[0; HEADER_SIZE]);
    if !packet.is_change_user_packet {
        b.extend_from_slice(&packet.client_flags.to_le_bytes());
        b.extend_from_slice(&packet.max_packet_size.to_le_bytes());
        b.push(packet.charset_no as u8);
        b.extend_from_slice(&[0; 23]);
    }
    if !(packet.send_auth_data || packet.is_change_user_packet) {
        return Ok(b);
    }
    let user = c_str(packet.user);
    b.extend_from_slice(&user[..user.len().min(MYSQLND_MAX_ALLOWED_USER_LEN)]);
    b.push(0);
    if packet.auth_data.len() > 0xFF {
        return Err(true);
    }
    b.push(packet.auth_data.len() as u8);
    b.extend_from_slice(packet.auth_data);
    if !packet.db.is_empty() {
        b.extend_from_slice(&packet.db[..packet.db.len().min(MYSQLND_MAX_ALLOWED_DB_LEN)]);
        b.push(0);
    } else if packet.is_change_user_packet {
        b.push(0);
    }
    if packet.is_change_user_packet && packet.charset_no != 0 {
        b.extend_from_slice(&(packet.charset_no as u16).to_le_bytes());
    }
    if let Some(name) = packet.auth_plugin_name {
        let name = c_str(name);
        b.extend_from_slice(&name[..name.len().min(AUTH_WRITE_BUFFER_LEN - b.len() - 1)]);
        b.push(0);
    }
    if let Some(attrs) = packet.connect_attr.as_ref().filter(|a| !a.is_empty()) {
        let mut payload = Vec::new();
        for (k, v) in attrs.iter() {
            let rhp_values::ArrayKey::Str(k) = k else {
                continue;
            };
            // set_client_option_2d only stores strings.
            let Value::Str(v) = v else { continue };
            for s in [k.as_bytes(), v.as_bytes()] {
                net_store_length(&mut payload, s.len() as u64);
                payload.extend_from_slice(s);
            }
        }
        let n = payload.len();
        // Attributes that do not fit are left out.
        if AUTH_WRITE_BUFFER_LEN >= n + net_store_length_size(n as u64) + b.len() {
            net_store_length(&mut b, n as u64);
            b.extend_from_slice(&payload);
        }
    }
    Ok(b)
}

/// `php_mysqlnd_auth_write`. A change of the user is a command, whose packet
/// this is the argument of.
pub(crate) fn auth_write(conn: &ConnData, cx: &mut Cx, packet: &Auth, silent: bool) -> Status {
    let mut buffer = auth_packet(packet).map_err(|_| {
        let msg = "Authentication data too long. Won't fit into the buffer and will be truncated. Authentication will thus fail";
        conn.error_info
            .set_client_error(CR_UNKNOWN_ERROR, UNKNOWN_SQLSTATE, msg);
        cx.warn(msg);
        Fail
    })?;
    if packet.is_change_user_packet {
        return super::commands::change_user(conn, cx, &buffer[HEADER_SIZE..], silent);
    }
    conn.send(cx, &mut buffer).inspect_err(|_| {
        conn.state.set(ConnState::QuitSent);
    })
}

/// `MYSQLND_PACKET_AUTH_RESPONSE`.
#[derive(Default)]
pub(crate) struct AuthResponse {
    pub(crate) response_code: u8,
    pub(crate) error: Option<PacketError>,
    pub(crate) new_auth: Option<AuthSwitch>,
    pub(crate) message: Option<MndStr>,
    pub(crate) warning_count: u32,
    pub(crate) affected_rows: u64,
    pub(crate) last_insert_id: u64,
    pub(crate) server_status: u32,
}

/// `php_mysqlnd_auth_response_read`.
fn parse_auth_response(r: &mut Reader) -> Result<AuthResponse, Bad> {
    let mut packet = AuthResponse::default();
    r.need(1, 737)?;
    packet.response_code = r.u8()?;
    if packet.response_code == 0xFE {
        // Authentication Switch Response. The caller looks at the code even
        // when the rest is malformed.
        match r.need(1, 742).and_then(|()| r.auth_switch(757)) {
            Ok(switch) => packet.new_auth = Some(switch),
            Err(Bad::Premature(line)) => premature(r.diags, line, "AUTH_RESPONSE"),
            Err(bad) => return Err(bad),
        }
        return Ok(packet);
    }
    r.need(1, 742)?;
    match packet.response_code {
        ERROR_MARKER => packet.error = Some(r.error()),
        _ => {
            packet.affected_rows = r.field_length_ll(778)?;
            packet.last_insert_id = r.field_length_ll(784)?;
            r.need(4, 788)?;
            packet.server_status = r.u16()?;
            packet.warning_count = r.u16()?;
            if r.p < r.size {
                let net_len = r.field_length();
                if ((r.size - r.p) as u64) < net_len {
                    r.diags
                        .docref("OK packet message length is past the packet size");
                    return Err(Bad::Fail);
                }
                packet.message = alloc::message(r.take(net_len as usize)?);
            }
        }
    }
    Ok(packet)
}

pub(crate) fn auth_response_read(conn: &ConnData, cx: &mut Cx) -> Result<AuthResponse, Fail> {
    // The C passes PROT_OK_PACKET to the reader.
    read_packet(
        conn,
        cx,
        PacketType::Ok,
        "AUTH_RESPONSE",
        parse_auth_response,
    )
}

/// `php_mysqlnd_change_auth_response_write`, and the other packets of the
/// authentication plugins that are only data.
pub(crate) fn auth_data_write(conn: &ConnData, cx: &mut Cx, auth_data: &[u8]) -> Status {
    let mut buffer = vec![0; HEADER_SIZE];
    buffer.extend_from_slice(auth_data);
    let too_long = conn.protocol_frame_codec.borrow().cmd_buffer.len() < buffer.len();
    let _block = too_long.then(|| Block::emalloc(buffer.len()));
    conn.send(cx, &mut buffer)
}

/// `MYSQLND_PACKET_OK`.
#[derive(Default)]
pub(crate) struct OkPacket {
    pub(crate) field_count: u8,
    pub(crate) affected_rows: u64,
    pub(crate) last_insert_id: u64,
    pub(crate) server_status: u32,
    pub(crate) warning_count: u32,
    pub(crate) message: Option<MndStr>,
    pub(crate) error: Option<PacketError>,
}

/// `php_mysqlnd_ok_read`.
fn parse_ok(r: &mut Reader) -> Result<OkPacket, Bad> {
    let mut packet = OkPacket::default();
    r.need(1, 911)?;
    packet.field_count = r.u8()?;
    r.need(1, 916)?;
    if packet.field_count == ERROR_MARKER {
        packet.error = Some(r.error());
        return Ok(packet);
    }
    packet.affected_rows = r.field_length_ll(930)?;
    packet.last_insert_id = r.field_length_ll(936)?;
    r.need(4, 940)?;
    packet.server_status = r.u16()?;
    packet.warning_count = r.u16()?;
    if r.p < r.size {
        let net_len = r.field_length();
        if net_len == MYSQLND_INVALID_NET_FIELD_LENGTH {
            return Err(Bad::Premature(951));
        }
        // Bounded by the buffer and not by the packet, as in the C.
        let n = net_len.min((r.buf.len() - r.p) as u64) as usize;
        if net_len != 0 {
            packet.message = Some(MndStr::pestrndup(&r.buf[r.p..r.p + n], false));
        }
    }
    Ok(packet)
}

pub(crate) fn ok_read(conn: &ConnData, cx: &mut Cx) -> Result<OkPacket, Fail> {
    read_packet(conn, cx, PacketType::Ok, "OK", parse_ok)
}

/// `MYSQLND_PACKET_EOF`.
#[derive(Default)]
pub(crate) struct EofPacket {
    pub(crate) field_count: u8,
    pub(crate) warning_count: u32,
    pub(crate) server_status: u32,
    pub(crate) error: Option<PacketError>,
}

/// `php_mysqlnd_eof_read`.
fn parse_eof(r: &mut Reader) -> Result<EofPacket, Bad> {
    let mut packet = EofPacket::default();
    r.need(1, 1012)?;
    packet.field_count = r.u8()?;
    r.need(1, 1017)?;
    if packet.field_count == ERROR_MARKER {
        packet.error = Some(r.error());
        return Ok(packet);
    }
    r.need(4, 1033)?;
    packet.warning_count = r.u16()?;
    packet.server_status = r.u16()?;
    Ok(packet)
}

pub(crate) fn eof_read(conn: &ConnData, cx: &mut Cx) -> Result<EofPacket, Fail> {
    read_packet(conn, cx, PacketType::Eof, "EOF", parse_eof)
}

/// `php_mysqlnd_cmd_write`.
fn cmd_write(conn: &ConnData, cx: &mut Cx, command: u8, argument: &[u8]) -> Status {
    conn.stats.inc(STAT_PACKETS_SENT_CMD);
    let len = HEADER_SIZE + 1 + argument.len();
    // The command is put together in the command buffer when it fits.
    let mut buffer = {
        let pfc = &mut *conn.protocol_frame_codec.borrow_mut();
        // Every command starts with packet 0, or the server refuses it.
        pfc.reset();
        if !argument.is_empty() && len <= pfc.cmd_buffer.len() {
            std::mem::take(&mut pfc.cmd_buffer)
        } else {
            Vec::new()
        }
    };
    let own = buffer.is_empty();
    if own {
        buffer.resize(len, 0);
    }
    let _block = (own && !argument.is_empty()).then(|| Block::emalloc(len));
    buffer[HEADER_SIZE] = command;
    buffer[HEADER_SIZE + 1..len].copy_from_slice(argument);
    let sent = conn.send(cx, &mut buffer[..len]);
    if !own {
        conn.protocol_frame_codec.borrow_mut().cmd_buffer = buffer;
    } else if !argument.is_empty() {
        conn.stats.inc(STAT_CMD_BUFFER_TOO_SMALL);
    }
    sent.inspect_err(|_| conn.state.set(ConnState::QuitSent))
}

/// `MYSQLND_PACKET_RSET_HEADER`.
#[derive(Default)]
pub(crate) struct RsetHeader {
    /// 0: an upsert, `MYSQLND_NULL_LENGTH`: LOAD LOCAL.
    pub(crate) field_count: u64,
    pub(crate) warning_count: u32,
    pub(crate) server_status: u32,
    pub(crate) affected_rows: u64,
    pub(crate) last_insert_id: u64,
    pub(crate) info_or_local_file: Option<MndStr>,
    pub(crate) error: Option<PacketError>,
}

/// `php_mysqlnd_rset_header_read`.
fn parse_rset_header(r: &mut Reader) -> Result<RsetHeader, Bad> {
    let mut packet = RsetHeader::default();
    r.need(1, 1139)?;
    if r.buf[0] == ERROR_MARKER {
        r.p += 1;
        r.need(1, 1148)?;
        packet.error = Some(r.error());
        return Ok(packet);
    }
    packet.field_count = r.field_length();
    match packet.field_count {
        MYSQLND_INVALID_NET_FIELD_LENGTH => return Err(Bad::Premature(1158)),
        MYSQLND_NULL_LENGTH => {
            let name = r.rest();
            packet.info_or_local_file = Some(MndStr::pemalloc(name, r.size, false));
        }
        0 => {
            packet.affected_rows = r.field_length_ll(1183)?;
            packet.last_insert_id = r.field_length_ll(1189)?;
            r.need(4, 1193)?;
            packet.server_status = r.u16()?;
            packet.warning_count = r.u16()?;
            let len = r.field_length();
            if len != 0 && len != MYSQLND_INVALID_NET_FIELD_LENGTH {
                let left = (r.size - r.p) as u64;
                if left < len {
                    r.diags.docref(format!(
                        "RSET_HEADER packet additional data length is past {} bytes the packet size",
                        len - left
                    ));
                    return Err(Bad::Fail);
                }
                let info = r.take(len as usize)?;
                packet.info_or_local_file = Some(MndStr::pemalloc(info, info.len() + 1, false));
            }
        }
        _ => {}
    }
    Ok(packet)
}

pub(crate) fn rset_header_read(conn: &ConnData, cx: &mut Cx) -> Result<RsetHeader, Fail> {
    read_packet(
        conn,
        cx,
        PacketType::RsetHeader,
        "RSET_HEADER",
        parse_rset_header,
    )
}

/// `MYSQLND_PACKET_RES_FIELD`.
pub(crate) enum ResField {
    Field(Box<Field>),
    Error(PacketError),
    /// `skip_parsing`
    Skipped,
}

/// `READ_RSET_FIELD`.
fn rset_field_name(r: &mut Reader) -> Result<PhpStr, Bad> {
    let len = r.field_length();
    if len > (r.size - r.p) as u64 {
        r.diags
            .docref("Protocol error. Server sent NULL_LENGTH. The server is faulty");
        return Err(Bad::Fail);
    }
    Ok(PhpStr::from_slice(r.take(len as usize)?))
}

/// `php_mysqlnd_rset_field_read`.
fn parse_rset_field(r: &mut Reader, skip_parsing: bool) -> Result<ResField, Bad> {
    if skip_parsing {
        return Ok(ResField::Skipped);
    }
    r.need(1, 1297)?;
    if r.buf[0] == ERROR_MARKER {
        r.p += 1;
        r.need(1, 1301)?;
        return Ok(ResField::Error(r.error()));
    }
    if r.buf[0] == EODATA_MARKER && r.size < 8 {
        r.diags.docref("Premature EOF in result field metadata");
        return Err(Bad::Fail);
    }
    let mut meta = Box::new(Field {
        catalog: rset_field_name(r)?,
        db: rset_field_name(r)?,
        table: rset_field_name(r)?,
        org_table: rset_field_name(r)?,
        name: rset_field_name(r)?,
        org_name: rset_field_name(r)?,
        ..Field::default()
    });
    r.need(1, 1325)?;
    if r.buf[r.p] != 12 {
        r.diags
            .docref("Protocol error. Server sent false length. Expected 12");
    }
    r.need(1 + 12, 1333)?;
    r.p += 1;
    meta.charsetnr = r.u16()?;
    meta.length = u64::from(r.u32()?);
    meta.type_ = r.u8()?;
    meta.flags = r.u16()?;
    meta.decimals = u32::from(r.u8()?);
    r.p += 2;
    // Should we set NUM_FLAG (libmysql does it)?
    if (meta.type_ <= MYSQL_TYPE_INT24
        && (meta.type_ != MYSQL_TYPE_TIMESTAMP || meta.length == 14 || meta.length == 8))
        || meta.type_ == MYSQL_TYPE_YEAR
    {
        meta.flags |= NUM_FLAG;
    }
    if r.field_length() < MYSQLND_INVALID_NET_FIELD_LENGTH {
        r.diags.docref("Protocol error. Server sent default for unsupported field list (mysqlnd_wireprotocol.c:1373)");
        return Err(Bad::Fail);
    }
    Ok(ResField::Field(meta))
}

pub(crate) fn rset_field_read(
    conn: &ConnData,
    cx: &mut Cx,
    skip_parsing: bool,
) -> Result<ResField, Fail> {
    read_packet(conn, cx, PacketType::RsetFld, "Result set field", |r| {
        parse_rset_field(r, skip_parsing)
    })
}

/// `MYSQLND_MEMORY_POOL`: rows of a result set, in chunks of at least
/// `mysqlnd.mempool_default_size` bytes.
pub(crate) struct MemoryPool {
    arena_size: usize,
    chunks: Vec<Vec<u8>>,
}

/// The size of a `zend_arena`, which begins each arena.
pub(super) const ARENA_HEADER: usize = 24;

/// `MYSQLND_ROW_BUFFER`: a row's place in its pool.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct RowBuffer {
    chunk: u32,
    offset: u32,
    size: u32,
}

impl MemoryPool {
    pub(crate) fn new(arena_size: usize) -> MemoryPool {
        MemoryPool {
            arena_size,
            chunks: Vec::new(),
        }
    }

    /// `get_chunk` (zend_arena_alloc). `None` past php's hard memory limit,
    /// where the C does not return; the VM ends the process.
    fn get_chunk(&mut self, size: usize) -> Option<(RowBuffer, &mut [u8])> {
        let fits = |c: &Vec<u8>| c.capacity() - c.len() >= size;
        if !self.chunks.last().is_some_and(fits) {
            // An arena is no smaller than the one before.
            let last = self.chunks.last().map_or(self.arena_size, Vec::capacity);
            let arena = last.max(size + ARENA_HEADER);
            if !mem::alloc_check(arena) {
                return None;
            }
            self.chunks.push(Vec::with_capacity(arena));
            if mem::hard_oom_pending() {
                return None;
            }
        }
        let n = self.chunks.len() - 1;
        let chunk = &mut self.chunks[n];
        let offset = chunk.len();
        chunk.resize(offset + size, 0);
        let row = RowBuffer {
            chunk: n as u32,
            offset: offset as u32,
            size: size as u32,
        };
        Some((row, &mut chunk[offset..]))
    }

    /// `restore_state` to the pool's start: an unbuffered result set keeps
    /// one row.
    pub(crate) fn clear(&mut self) {
        self.chunks.truncate(1);
        if let Some(c) = self.chunks.first_mut() {
            c.clear();
        }
    }

    pub(crate) fn free(&mut self) {
        self.chunks = Vec::new();
    }

    pub(crate) fn row(&self, row: RowBuffer) -> &[u8] {
        let c = &self.chunks[row.chunk as usize];
        &c[row.offset as usize..row.offset as usize + row.size as usize]
    }
}

/// `MYSQLND_PACKET_ROW`: what one read of a row gave.
pub(crate) enum RowPacket {
    Row(RowBuffer),
    /// The warnings and the server's status, or nothing in a packet too
    /// short for them: the C's packet then keeps those it had.
    Eof(Option<(u32, u32)>),
}

/// `php_mysqlnd_read_row_ex`.
fn read_row_ex(
    conn: &ConnData,
    pool: &mut MemoryPool,
    diags: &mut Diags,
) -> Result<RowBuffer, PacketError> {
    let pfc = &mut *conn.protocol_frame_codec.borrow_mut();
    let vio = &mut *conn.vio.borrow_mut();
    let stats = &conn.stats;
    // The packet's own error info.
    let error_info = ErrorInfo::default();
    let gone = || {
        conn.state.set(ConnState::QuitSent);
        PacketError {
            error: MYSQLND_SERVER_GONE.into(),
            sqlstate: *UNKNOWN_SQLSTATE,
            error_no: CR_SERVER_GONE_ERROR,
        }
    };
    // No error of the connection: strict mode would throw it, and unwind the
    // frames that the message of the hard memory limit names.
    let hard_limit = || {
        conn.state.set(ConnState::QuitSent);
        PacketError {
            error: Vec::new(),
            sqlstate: *UNKNOWN_SQLSTATE,
            error_no: 0,
        }
    };
    let mut header = read_header(pfc, vio, stats, &error_info, diags).map_err(|_| gone())?;
    let mut buf = Vec::new();
    while header.size >= MYSQLND_MAX_PACKET_SIZE {
        let at = buf.len();
        if !mem::realloc_check(at, at + header.size) {
            return Err(hard_limit());
        }
        buf.reserve_exact(header.size);
        buf.resize(at + header.size, 0);
        pfc.receive(vio, &mut buf[at..], stats, diags)
            .map_err(|_| gone())?;
        header = read_header(pfc, vio, stats, &error_info, diags).map_err(|_| PacketError {
            error: error_info.error.borrow().clone(),
            sqlstate: error_info.sqlstate.get(),
            error_no: error_info.error_no.get(),
        })?;
    }
    let (row, p) = pool
        .get_chunk(buf.len() + header.size)
        .ok_or_else(hard_limit)?;
    p[..buf.len()].copy_from_slice(&buf);
    pfc.receive(vio, &mut p[buf.len()..], stats, diags)
        .map_err(|_| gone())?;
    Ok(row)
}

/// `php_mysqlnd_rowp_read`. `header_size` is the packet's, which is from the
/// row before when the statistic reads it. The caller raises `diags` once
/// the result is not borrowed.
pub(crate) fn rowp_read(
    conn: &ConnData,
    pool: &mut MemoryPool,
    header_size: &mut usize,
    binary_protocol: bool,
    diags: &mut Diags,
) -> Result<RowPacket, PacketError> {
    let row = read_row_ex(conn, pool, diags)?;
    conn.stats.inc_by(
        packet_type_to_statistic_byte_count(PacketType::Row),
        (HEADER_SIZE + *header_size) as u64,
    );
    conn.stats
        .inc(packet_type_to_statistic_packet_count(PacketType::Row));
    let p = pool.row(row);
    *header_size = p.len();
    match p.first() {
        // An error as part of the result set (bug #27876).
        Some(&ERROR_MARKER) => Err(read_error_from_line(&p[1..])),
        Some(&EODATA_MARKER) if p.len() < 8 => {
            let status = (p.len() >= 5).then(|| (uint2korr(&p[1..]), uint2korr(&p[3..])));
            Ok(RowPacket::Eof(status))
        }
        _ => {
            conn.stats.inc(if binary_protocol {
                STAT_ROWS_FETCHED_FROM_SERVER_PS
            } else {
                STAT_ROWS_FETCHED_FROM_SERVER_NORMAL
            });
            Ok(RowPacket::Row(row))
        }
    }
}

/// `atoll`: the number at the start of `s`, at most `i64::MAX`.
fn atoll(s: &[u8]) -> i64 {
    let (neg, n) = c_number(s);
    match (neg, n) {
        (true, n) => 0i64.checked_sub_unsigned(n).unwrap_or(i64::MIN),
        (false, n) => i64::try_from(n).unwrap_or(i64::MAX),
    }
}

/// `strtoull(s, NULL, 10)`.
fn strtoull(s: &[u8]) -> u64 {
    match c_number(s) {
        (true, u64::MAX) | (false, u64::MAX) => u64::MAX,
        (true, n) => n.wrapping_neg(),
        (false, n) => n,
    }
}

/// The sign and the digits at the start of `s`, at most `u64::MAX`.
fn c_number(s: &[u8]) -> (bool, u64) {
    let mut s = s.trim_ascii_start();
    let neg = s.first() == Some(&b'-');
    if neg || s.first() == Some(&b'+') {
        s = &s[1..];
    }
    let mut n = 0u64;
    for c in s.iter().take_while(|c| c.is_ascii_digit()) {
        n = n.saturating_mul(10).saturating_add(u64::from(c - b'0'));
    }
    (neg, n)
}

/// `php_mysqlnd_rowp_read_text_protocol`: decodes a row. `out` gets each
/// value; a malformed row stops with a warning.
pub(crate) fn rowp_read_text_protocol(
    row: &[u8],
    fields: &[Field],
    as_int_or_float: bool,
    count: &dyn Fn(usize, u64),
    diags: &mut Diags,
    mut out: impl FnMut(usize, Value),
) -> Status {
    let mut p = 0;
    let mut pure_data = 0;
    for (i, field) in fields.iter().enumerate() {
        let len = net_field_length(row, &mut p);
        if len == MYSQLND_NULL_LENGTH {
            out(i, Value::Null);
            continue;
        }
        if len > (row.len() - p) as u64 {
            diags.docref("Malformed server packet. Field length pointing after end of packet");
            return Err(Fail);
        }
        let len = len as usize;
        let s = &row[p..p + len];
        p += len;
        count(text_type_statistic(field.type_), 1);
        pure_data += len as u64;
        let v = if field.type_ == MYSQL_TYPE_BIT {
            // A bit mask, which has to become readable.
            match ps_fetch_from_1_to_8_bytes(field, s) {
                Value::Int(n) if !as_int_or_float => Value::str((n as u64).to_string()),
                v => v,
            }
        } else if !as_int_or_float {
            Value::Str(PhpStr::from_slice(s))
        } else {
            let bind = perm_bind(field.type_);
            match bind.php_type {
                PhpType::Long if field.flags & ZEROFILL_FLAG == 0 => {
                    if bind.pack_len < 8 {
                        Value::Int(atoll(s))
                    } else {
                        let v = strtoull(s);
                        if field.flags & UNSIGNED_FLAG != 0 && v > i64::MAX as u64 {
                            Value::Str(PhpStr::from_slice(s))
                        } else {
                            Value::Int(v as i64)
                        }
                    }
                }
                PhpType::Double => Value::Float(super::ps_codec::strtod(s)),
                _ => Value::Str(PhpStr::from_slice(s)),
            }
        };
        out(i, v);
    }
    count(STAT_BYTES_RECEIVED_PURE_DATA_TEXT, pure_data);
    Ok(())
}

/// `php_mysqlnd_rowp_read_binary_protocol`.
pub(crate) fn rowp_read_binary_protocol(
    row: &[u8],
    fields: &[Field],
    count: &dyn Fn(usize, u64),
    diags: &mut Diags,
    mut out: impl FnMut(usize, Value),
) -> Status {
    // A status byte, then the bits of the NULLs, the first two reserved.
    let nulls = row.get(1..).unwrap_or_default();
    let mut p = 1 + (fields.len() + 9) / 8;
    for (i, field) in fields.iter().enumerate() {
        let start = p;
        let bit = i + 2;
        // Bits behind a row that is too short: the C reads them; it fails at
        // the first field that is not NULL.
        let null = nulls.get(bit / 8).is_some_and(|b| b & 1 << (bit % 8) != 0);
        let (v, statistic) = if null {
            (Value::Null, STAT_BINARY_TYPE_FETCHED_NULL)
        } else {
            if row.len() <= p {
                diags.docref("Malformed server packet. No packet space left for the field");
                return Err(Fail);
            }
            let v = ps_fetch(field, row, &mut p, diags)?;
            (v, binary_type_statistic(field.type_))
        };
        count(statistic, 1);
        let len = match &v {
            Value::Str(s) => s.len(),
            _ => p - start,
        };
        count(STAT_BYTES_RECEIVED_PURE_DATA_PS, len as u64);
        out(i, v);
    }
    Ok(())
}

/// The statistic of a value of each type, in the text protocol.
fn text_type_statistic(t: u8) -> usize {
    match t {
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => STAT_TEXT_TYPE_FETCHED_DECIMAL,
        MYSQL_TYPE_TINY => STAT_TEXT_TYPE_FETCHED_INT8,
        MYSQL_TYPE_SHORT => STAT_TEXT_TYPE_FETCHED_INT16,
        MYSQL_TYPE_LONG => STAT_TEXT_TYPE_FETCHED_INT32,
        MYSQL_TYPE_FLOAT => STAT_TEXT_TYPE_FETCHED_FLOAT,
        MYSQL_TYPE_DOUBLE => STAT_TEXT_TYPE_FETCHED_DOUBLE,
        MYSQL_TYPE_NULL => STAT_TEXT_TYPE_FETCHED_NULL,
        MYSQL_TYPE_TIMESTAMP => STAT_TEXT_TYPE_FETCHED_TIMESTAMP,
        MYSQL_TYPE_LONGLONG => STAT_TEXT_TYPE_FETCHED_INT64,
        MYSQL_TYPE_INT24 => STAT_TEXT_TYPE_FETCHED_INT24,
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => STAT_TEXT_TYPE_FETCHED_DATE,
        MYSQL_TYPE_TIME => STAT_TEXT_TYPE_FETCHED_TIME,
        MYSQL_TYPE_DATETIME => STAT_TEXT_TYPE_FETCHED_DATETIME,
        MYSQL_TYPE_YEAR => STAT_TEXT_TYPE_FETCHED_YEAR,
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING | MYSQL_TYPE_STRING => {
            STAT_TEXT_TYPE_FETCHED_STRING
        }
        MYSQL_TYPE_BIT => STAT_TEXT_TYPE_FETCHED_BIT,
        MYSQL_TYPE_ENUM => STAT_TEXT_TYPE_FETCHED_ENUM,
        MYSQL_TYPE_SET => STAT_TEXT_TYPE_FETCHED_SET,
        MYSQL_TYPE_JSON => STAT_TEXT_TYPE_FETCHED_JSON,
        MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB
        | MYSQL_TYPE_BLOB
        | MYSQL_TYPE_VECTOR => STAT_TEXT_TYPE_FETCHED_BLOB,
        MYSQL_TYPE_GEOMETRY => STAT_TEXT_TYPE_FETCHED_GEOMETRY,
        _ => STAT_TEXT_TYPE_FETCHED_OTHER,
    }
}

/// The statistic of a value of each type, in the binary protocol.
fn binary_type_statistic(t: u8) -> usize {
    match t {
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => STAT_BINARY_TYPE_FETCHED_DECIMAL,
        MYSQL_TYPE_TINY => STAT_BINARY_TYPE_FETCHED_INT8,
        MYSQL_TYPE_SHORT => STAT_BINARY_TYPE_FETCHED_INT16,
        MYSQL_TYPE_LONG => STAT_BINARY_TYPE_FETCHED_INT32,
        MYSQL_TYPE_FLOAT => STAT_BINARY_TYPE_FETCHED_FLOAT,
        MYSQL_TYPE_DOUBLE => STAT_BINARY_TYPE_FETCHED_DOUBLE,
        MYSQL_TYPE_NULL => STAT_BINARY_TYPE_FETCHED_NULL,
        MYSQL_TYPE_TIMESTAMP => STAT_BINARY_TYPE_FETCHED_TIMESTAMP,
        MYSQL_TYPE_LONGLONG => STAT_BINARY_TYPE_FETCHED_INT64,
        MYSQL_TYPE_INT24 => STAT_BINARY_TYPE_FETCHED_INT24,
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => STAT_BINARY_TYPE_FETCHED_DATE,
        MYSQL_TYPE_TIME => STAT_BINARY_TYPE_FETCHED_TIME,
        MYSQL_TYPE_DATETIME => STAT_BINARY_TYPE_FETCHED_DATETIME,
        MYSQL_TYPE_YEAR => STAT_BINARY_TYPE_FETCHED_YEAR,
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING | MYSQL_TYPE_STRING => {
            STAT_BINARY_TYPE_FETCHED_STRING
        }
        MYSQL_TYPE_BIT => STAT_BINARY_TYPE_FETCHED_BIT,
        MYSQL_TYPE_ENUM => STAT_BINARY_TYPE_FETCHED_ENUM,
        MYSQL_TYPE_SET => STAT_BINARY_TYPE_FETCHED_SET,
        MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB
        | MYSQL_TYPE_BLOB
        | MYSQL_TYPE_VECTOR => STAT_BINARY_TYPE_FETCHED_BLOB,
        MYSQL_TYPE_GEOMETRY => STAT_BINARY_TYPE_FETCHED_GEOMETRY,
        _ => STAT_BINARY_TYPE_FETCHED_OTHER,
    }
}

/// `php_mysqlnd_stats_read`: COM_STATISTICS' answer is only a text.
pub(crate) fn stats_read(conn: &ConnData, cx: &mut Cx) -> Result<MndStr, Fail> {
    read_packet(conn, cx, PacketType::Stats, "", |r| {
        let text = r.packet();
        Ok(MndStr::pemalloc(text, text.len() + 1, false))
    })
}

/// `MYSQLND_PACKET_PREPARE_RESPONSE`.
#[derive(Default)]
pub(crate) struct PrepareResponse {
    pub(crate) stmt_id: u32,
    pub(crate) field_count: u32,
    pub(crate) param_count: u32,
    pub(crate) warning_count: u32,
    pub(crate) error: Option<PacketError>,
}

/// `php_mysqlnd_prepare_read`.
fn parse_prepare(r: &mut Reader) -> Result<PrepareResponse, Bad> {
    const PREPARE_RESPONSE_SIZE_41: usize = 9;
    const PREPARE_RESPONSE_SIZE_50: usize = 12;
    let mut packet = PrepareResponse::default();
    r.need(1, 1928)?;
    let error_code = r.u8()?;
    r.need(1, 1933)?;
    if error_code == ERROR_MARKER {
        packet.error = Some(r.error());
        return Ok(packet);
    }
    if r.size != PREPARE_RESPONSE_SIZE_41 && r.size < PREPARE_RESPONSE_SIZE_50 {
        r.diags.error(format!(
            "Wrong COM_STMT_PREPARE response size. Received {}",
            r.size
        ));
        return Err(Bad::Fail);
    }
    r.need(8, 1953)?;
    packet.stmt_id = r.u32()?;
    packet.field_count = r.u16()?;
    packet.param_count = r.u16()?;
    if r.size > 9 {
        r.need(3, 1966)?;
        r.p += 1;
        packet.warning_count = r.u16()?;
    }
    Ok(packet)
}

pub(crate) fn prepare_read(conn: &ConnData, cx: &mut Cx) -> Result<PrepareResponse, Fail> {
    read_packet(conn, cx, PacketType::PrepareResp, "PREPARE", parse_prepare)
}

/// `MYSQLND_PACKET_CHG_USER_RESPONSE`.
#[derive(Default)]
pub(crate) struct ChgUserResponse {
    pub(crate) response_code: u8,
    pub(crate) error: Option<PacketError>,
    pub(crate) new_auth: Option<AuthSwitch>,
    /// The reader failed, but the C's caller looks at the packet all the
    /// same.
    pub(crate) failed: bool,
}

/// `php_mysqlnd_chg_user_read`.
fn parse_chg_user(r: &mut Reader) -> Result<ChgUserResponse, Bad> {
    let mut packet = ChgUserResponse::default();
    r.need(1, 2007)?;
    packet.response_code = r.u8()?;
    // (The C's test for server_asked_323_auth looks at capabilities that
    // nobody sets in this packet.)
    if packet.response_code == ERROR_MARKER {
        packet.error = Some(r.error());
    }
    if r.size == 1 {
        premature(r.diags, 2032, "CHANGE_USER");
        packet.failed = true;
        return Ok(packet);
    }
    if packet.response_code == 0xFE {
        // The caller looks at the code even when the rest is malformed.
        match r.auth_switch(2037) {
            Ok(switch) => packet.new_auth = Some(switch),
            Err(_) => {
                premature(r.diags, 2037, "CHANGE_USER");
                packet.failed = true;
            }
        }
    }
    Ok(packet)
}

pub(crate) fn chg_user_read(conn: &ConnData, cx: &mut Cx) -> Result<ChgUserResponse, Fail> {
    read_packet(
        conn,
        cx,
        PacketType::ChgUserResp,
        "CHANGE_USER",
        parse_chg_user,
    )
}

/// `php_mysqlnd_sha256_pk_request_response_read`: the server's public key.
pub(crate) fn sha256_pk_request_response_read(
    conn: &ConnData,
    cx: &mut Cx,
) -> Result<MndStr, Fail> {
    read_packet(
        conn,
        cx,
        PacketType::Sha256PkRequestResponse,
        "SHA256_PK_REQUEST_RESPONSE",
        |r| {
            r.need(1, 2123)?;
            r.p += 1;
            r.need(1, 2126)?;
            let key = r.rest();
            Ok(MndStr::pemalloc(key, key.len() + 1, false))
        },
    )
}

/// `MYSQLND_PACKET_CACHED_SHA2_RESULT`, as it is read.
#[derive(Default)]
pub(crate) struct CachedSha2Result {
    pub(crate) response_code: u8,
    pub(crate) error: Option<PacketError>,
    pub(crate) new_auth: Option<AuthSwitch>,
}

/// `php_mysqlnd_cached_sha2_result_read`.
fn parse_cached_sha2_result(r: &mut Reader) -> Result<CachedSha2Result, Bad> {
    let mut packet = CachedSha2Result::default();
    r.need(1, 2202)?;
    packet.response_code = r.u8()?;
    r.need(1, 2206)?;
    match packet.response_code {
        ERROR_MARKER => packet.error = Some(r.error()),
        0xFE => packet.new_auth = Some(r.auth_switch(2221)?),
        // Not really the response code, but the C reuses the field: 3 for
        // the fast authentication, 4 for the full one.
        _ => packet.response_code = r.u8()?,
    }
    Ok(packet)
}

pub(crate) fn cached_sha2_result_read(
    conn: &ConnData,
    cx: &mut Cx,
) -> Result<CachedSha2Result, Fail> {
    read_packet(
        conn,
        cx,
        PacketType::CachedSha2Result,
        "SHA256_PK_REQUEST_RESPONSE",
        parse_cached_sha2_result,
    )
}

/// `mysqlnd_protocol::send_command`.
pub(crate) fn send_command(
    conn: &ConnData,
    cx: &mut Cx,
    command: u8,
    arg: &[u8],
    silent: bool,
) -> Status {
    let error_info = &conn.error_info;
    match conn.state.get() {
        ConnState::Ready => {}
        ConnState::QuitSent => {
            error_info.set_client_error(
                CR_SERVER_GONE_ERROR,
                UNKNOWN_SQLSTATE,
                MYSQLND_SERVER_GONE,
            );
            return Err(Fail);
        }
        _ => {
            error_info.set_client_error(
                CR_COMMANDS_OUT_OF_SYNC,
                UNKNOWN_SQLSTATE,
                MYSQLND_OUT_OF_SYNC,
            );
            return Err(Fail);
        }
    }
    conn.upsert_status.set_affected_rows_to_error();
    error_info.reset();
    // COM_SLEEP has no statistic.
    conn.stats.inc(STAT_COM_QUIT + usize::from(command) - 1);
    if cmd_write(conn, cx, command, arg).is_err() {
        if !silent && error_info.error_no.get() != CR_SERVER_GONE_ERROR {
            cx.error(
                crate::E_WARNING,
                format!(
                    "Error while sending {} packet. PID={}",
                    MYSQLND_COMMAND_TO_TEXT[usize::from(command)],
                    std::process::id()
                ),
            );
        }
        conn.state.set(ConnState::QuitSent);
        let _ = conn.send_close(cx);
        return Err(Fail);
    }
    Ok(())
}

/// `mysqlnd_protocol::send_command_handle_OK`.
fn send_command_handle_ok(conn: &ConnData, cx: &mut Cx, ignore_upsert_status: bool) -> Status {
    let (error_info, upsert) = (&conn.error_info, &conn.upsert_status);
    let ok = ok_read(conn, cx).inspect_err(|_| {
        if error_info.error_no.get() != CR_SERVER_GONE_ERROR {
            error_info.set_client_error(CR_MALFORMED_PACKET, UNKNOWN_SQLSTATE, "Malformed packet");
        }
    })?;
    if let Some(e) = &ok.error {
        error_info.set_client_error(e.error_no, &e.sqlstate, &e.error);
        // An error packet has no server status, so it cannot say whether more
        // results follow. An error ends a statement, whatever it is.
        upsert
            .server_status
            .set(upsert.server_status.get() & !SERVER_MORE_RESULTS_EXISTS);
        upsert.set_affected_rows_to_error();
        return Err(Fail);
    }
    let message = ok.message.as_ref();
    *conn.last_message.borrow_mut() = message.map(|m| MndStr::pestrndup(&**m, false));
    if !ignore_upsert_status {
        upsert.warning_count.set(ok.warning_count);
        upsert.server_status.set(ok.server_status);
        upsert.affected_rows.set(ok.affected_rows);
        upsert.last_insert_id.set(ok.last_insert_id);
    }
    Ok(())
}

/// `mysqlnd_protocol::send_command_handle_EOF`: an error of the server is
/// only in the error info.
fn send_command_handle_eof(conn: &ConnData, cx: &mut Cx) -> Status {
    let error_info = &conn.error_info;
    let malformed =
        || error_info.set_client_error(CR_MALFORMED_PACKET, UNKNOWN_SQLSTATE, "Malformed packet");
    let response = eof_read(conn, cx).inspect_err(|_| malformed())?;
    if let Some(e) = &response.error {
        error_info.set_client_error(e.error_no, &e.sqlstate, &e.error);
        conn.upsert_status.set_affected_rows_to_error();
    } else if response.field_count != EODATA_MARKER {
        malformed();
        cx.warn(format!(
            "EOF packet expected, field count wasn't 0xFE but 0x{:2X}",
            response.field_count
        ));
    }
    Ok(())
}

/// `mysqlnd_protocol::send_command_handle_response`.
pub(crate) fn send_command_handle_response(
    conn: &ConnData,
    cx: &mut Cx,
    ok_packet: PacketType,
    silent: bool,
    command: u8,
    ignore_upsert_status: bool,
) -> Status {
    let ret = match ok_packet {
        PacketType::Eof => send_command_handle_eof(conn, cx),
        _ => send_command_handle_ok(conn, cx, ignore_upsert_status),
    };
    if !silent && conn.error_info.error_no.get() == CR_MALFORMED_PACKET {
        cx.warn(format!(
            "Error while reading {}'s response packet. PID={}",
            MYSQLND_COMMAND_TO_TEXT[usize::from(command)],
            std::process::id()
        ));
    }
    ret
}

#[cfg(test)]
mod tests;
