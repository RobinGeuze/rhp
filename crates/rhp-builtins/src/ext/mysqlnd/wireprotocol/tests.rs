//! What a hostile server can send: every length, count and offset is
//! checked, and the messages name the C's lines.

use super::*;
use crate::ext::mysqlnd::ps_codec::known_type;

/// Parses `packet` at the start of a command buffer with something behind it.
fn parse<T>(
    packet: &[u8],
    f: impl FnOnce(&mut Reader) -> Result<T, Bad>,
) -> (Option<T>, Vec<String>) {
    let mut buf = packet.to_vec();
    buf.resize(packet.len().max(4096), 0xFC);
    let mut diags = Diags::default();
    let r = parse_packet(&buf, packet.len(), "TEST", &mut diags, f);
    let messages = diags.messages().iter().map(|m| m.to_string()).collect();
    (r.ok(), messages)
}

fn field(type_: u8, flags: u32) -> Field {
    Field {
        type_,
        flags,
        length: 64,
        decimals: 31,
        ..Field::default()
    }
}

/// A row in the text protocol, and what it said.
fn text(row: &[u8], fields: &[Field], native: bool) -> (Status, Vec<Value>, Vec<String>) {
    let mut diags = Diags::default();
    let mut out = Vec::new();
    let r = rowp_read_text_protocol(row, fields, native, &|_, _| (), &mut diags, |_, v| {
        out.push(v);
    });
    let messages = diags.messages().iter().map(|m| m.to_string()).collect();
    (r, out, messages)
}

const PREMATURE: &str = "TEST packet shorter than expected";

#[test]
fn length_encoded_numbers() {
    for n in [
        0,
        250,
        251,
        0xFFFF,
        0x1_0000,
        0xFF_FFFF,
        0x100_0000,
        u64::MAX,
    ] {
        let mut b = Vec::new();
        net_store_length(&mut b, n);
        assert_eq!(b.len(), net_store_length_size(n));
        let mut p = 0;
        assert_eq!(net_field_length_ll(&b, &mut p), Some(n));
        assert_eq!(p, b.len());
        // The other reader takes four of the eight bytes, as the C's.
        let mut p = 0;
        assert_eq!(net_field_length(&b, &mut p), n & 0xFFFF_FFFF);
        assert_eq!(p, b.len());
        // Cut short: never behind the end.
        for cut in 0..b.len() {
            let mut p = 0;
            net_field_length(&b[..cut], &mut p);
            assert!(p <= cut);
        }
    }
    let mut p = 0;
    assert_eq!(net_field_length(&[251], &mut p), MYSQLND_NULL_LENGTH);
}

#[test]
fn a_value_longer_than_its_row() {
    let f = [
        field(MYSQL_TYPE_VAR_STRING, 0),
        field(MYSQL_TYPE_VAR_STRING, 0),
    ];
    let malformed = "Malformed server packet. Field length pointing after end of packet";
    let (r, out, m) = text(b"\x01a\x02b", &f, false);
    assert!(r.is_err());
    assert_eq!((out.len(), m), (1, vec![malformed.to_string()]));
    // Nor does the greatest length wrap around.
    let (r, _, m) = text(b"\xFE\xFE\xFF\xFF\xFF\xFF\xFF\xFF\xFFabc", &f, false);
    assert!(r.is_err());
    assert_eq!(m, [malformed]);
    let (r, out, _) = text(b"\xFB\x01b", &f, false);
    assert!(r.is_ok());
    assert!(matches!(&out[..], [Value::Null, Value::Str(_)]));
}

#[test]
fn numbers_stay_strings_when_they_do_not_fit() {
    let f = [field(MYSQL_TYPE_LONGLONG, UNSIGNED_FLAG)];
    let one = |row: &[u8], f: &[Field]| text(row, f, true).1.remove(0);
    assert!(matches!(one(b"\x0212", &f), Value::Int(12)));
    assert!(matches!(
        one(b"\x1418446744073709551615", &f),
        Value::Str(s) if s.as_bytes() == b"18446744073709551615"
    ));
    let f = [field(MYSQL_TYPE_DOUBLE, 0)];
    assert!(matches!(one(b"\x031.5", &f), Value::Float(x) if x == 1.5));
}

#[test]
fn errors_need_their_bytes() {
    let e = read_error_from_line(b"\x28\x04#42000You have");
    assert_eq!(
        (e.error_no, &e.sqlstate, &e.error[..]),
        (1064, b"42000", &b"You have"[..])
    );
    // A SQLSTATE that is cut short.
    let e = read_error_from_line(b"\x28\x04#420");
    assert_eq!((e.error_no, &e.sqlstate), (1064, UNKNOWN_SQLSTATE));
    assert_eq!(read_error_from_line(b"\x28").error_no, CR_UNKNOWN_ERROR);
    assert_eq!(read_error_from_line(b"").error_no, CR_UNKNOWN_ERROR);
}

#[test]
fn an_auth_switch_without_a_terminator() {
    let (r, m) = parse(b"\xFEmysql_native_password", parse_auth_response);
    let r = r.expect("the caller looks at the code");
    assert_eq!((r.response_code, r.new_auth), (0xFE, None));
    assert_eq!(
        m,
        [
            "Premature end of data (mysqlnd_wireprotocol.c:757)",
            "AUTH_RESPONSE packet shorter than expected"
        ]
    );
    let (r, m) = parse(b"\xFEplugin\0data", parse_auth_response);
    let switch = r.and_then(|r| r.new_auth).expect("a switch");
    assert_eq!(
        (&switch.protocol[..], &switch.data[..]),
        (&b"plugin"[..], &b"data"[..])
    );
    assert!(m.is_empty());
}

#[test]
fn a_message_behind_its_packet() {
    // affected rows, insert id, status, warnings, then a length of 100.
    let (r, m) = parse(b"\x00\x00\x00\x02\x00\x00\x00\x64abc", parse_auth_response);
    assert!(r.is_none());
    assert_eq!(m, ["OK packet message length is past the packet size"]);
}

#[test]
fn greetings_cut_short() {
    let greet = b"\x0a8.4.13\0\x01\0\0\0abcdefgh\0\xff\xf7\xff\x02\0\xff\xdf\x15\0\0\0\0\0\0\0\0\0\0ijklmnopqrst\0caching_sha2_password\0";
    let (r, m) = parse(greet, parse_greet);
    let r = r.expect("a greeting");
    assert_eq!(r.server_version, b"8.4.13");
    assert_eq!(&r.authentication_plugin_data[..20], b"abcdefghijklmnopqrst");
    assert!(m.is_empty());
    for cut in 0..40 {
        // No panic, and nothing that reads as a whole greeting.
        let (r, m) = parse(&greet[..cut], parse_greet);
        if r.is_none() {
            assert!(m.iter().any(|m| m == PREMATURE), "{cut}");
        }
    }
}

#[test]
fn rows_are_kept_in_chunks() {
    let mut pool = MemoryPool::new(16);
    let rows: Vec<RowBuffer> = (0..100u8)
        .map(|n| {
            let (row, b) = pool.get_chunk(n as usize).expect("no limit");
            b.fill(n);
            row
        })
        .collect();
    for (n, row) in rows.into_iter().enumerate() {
        assert_eq!(pool.row(row), vec![n as u8; n]);
    }
}

/// xorshift: the same packets every time.
fn random(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn random_packets_never_panic() {
    let mut s = 0x9E37_79B9_7F4A_7C15;
    let types: Vec<u8> = (0..=255).filter(|t| known_type(*t)).collect();
    for _ in 0..40_000 {
        let len = random(&mut s) % 60;
        let mut b: Vec<u8> = (0..len).map(|_| random(&mut s) as u8).collect();
        // Markers and small numbers are what gets far.
        for x in &mut b {
            match random(&mut s) % 4 {
                0 => *x = [0, 1, 4, 8, 11, 12, 250, 251, 252, 253, 254, 255][*x as usize % 12],
                1 => *x %= 16,
                _ => {}
            }
        }
        if b.is_empty() {
            continue;
        }
        parse(&b, parse_greet);
        parse(&b, parse_auth_response);
        parse(&b, parse_ok);
        parse(&b, parse_eof);
        parse(&b, parse_rset_header);
        parse(&b, |r| parse_rset_field(r, false));
        parse(&b, |r| parse_rset_field(r, true));
        parse(&b, parse_prepare);
        parse(&b, |r| parse_chg_user(r, CLIENT_SECURE_CONNECTION));
        parse(&b, parse_cached_sha2_result);
        read_error_from_line(&b);
        let fields: Vec<Field> = (0..random(&mut s) % 12)
            .map(|_| {
                let t = types[random(&mut s) as usize % types.len()];
                field(t, random(&mut s) as u32)
            })
            .collect();
        let _ = text(&b, &fields, false);
        let _ = text(&b, &fields, true);
        let mut diags = Diags::default();
        let _ = rowp_read_binary_protocol(&b, &fields, &|_, _| (), &mut diags, |_, _| ());
    }
}
