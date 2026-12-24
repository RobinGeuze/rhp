//! ext/mysqlnd under ext/mysqli against php, with a server that this test
//! plays: no MySQL is needed. A server is not trusted, so most replies are
//! broken ones. Skips without a `php` that has mysqli built in.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::time::Duration;

use rhp_difftest::{diff_source, php_available, run_php, run_rhp, Rng};

// memory_limit counts what the engine allocates.
#[global_allocator]
static ALLOC: rhp_values::mem::CountingAlloc = rhp_values::mem::CountingAlloc;

/// What the server sends: a greeting, then one reply per packet it gets.
type Replies = Vec<Vec<u8>>;

fn packet(sequence: u8, payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() as u32).to_le_bytes();
    [&len[..3], &[sequence], payload].concat()
}

fn greeting() -> Vec<u8> {
    let mut p = b"\x0a8.4.13\0\x07\0\0\0abcdefgh\0".to_vec();
    // Capabilities without TLS and compression, utf8mb4, autocommit.
    p.extend_from_slice(&[0xDF, 0xF7, 0x2D, 2, 0, 0x08, 0, 21]);
    p.extend_from_slice(&[0; 10]);
    p.extend_from_slice(b"ijklmnopqrst\0mysql_native_password\0");
    packet(0, &p)
}

fn ok(sequence: u8) -> Vec<u8> {
    packet(sequence, &[0, 0, 0, 2, 0, 0, 0])
}

/// A result of an int and a string column: three rows.
fn result() -> Vec<u8> {
    let field = |sequence, name: &[u8], charset: u8, type_: u8| {
        let mut p = b"\x03def\x02db\x01t\x01t".to_vec();
        for _ in 0..2 {
            p.push(name.len() as u8);
            p.extend_from_slice(name);
        }
        p.extend_from_slice(&[12, charset, 0, 11, 0, 0, 0, type_, 1, 0, 0, 0, 0]);
        packet(sequence, &p)
    };
    [
        packet(1, &[2]),
        field(2, b"id", 63, 3),
        field(3, b"name", 45, 253),
        packet(4, &[0xFE, 0, 0, 2, 0]),
        packet(5, b"\x011\x03one"),
        packet(6, b"\x012\xFB"),
        packet(7, b"\x0233\x05three"),
        packet(8, &[0xFE, 0, 0, 2, 0]),
    ]
    .concat()
}

/// Reads one packet of the client; `false` when it has none to send.
fn read_packet(s: &mut TcpStream) -> bool {
    let mut header = [0; 4];
    if s.read_exact(&mut header).is_err() {
        return false;
    }
    let len = u32::from_le_bytes([header[0], header[1], header[2], 0]);
    let mut body = vec![0; len as usize];
    s.read_exact(&mut body).is_ok()
}

fn serve(s: &mut TcpStream, replies: &Replies) -> std::io::Result<()> {
    s.set_nodelay(true)?;
    // A client that waits for the rest of a packet gets the end instead.
    s.set_read_timeout(Some(Duration::from_millis(150)))?;
    for (n, reply) in replies.iter().enumerate() {
        if n > 0 && !read_packet(s) {
            break;
        }
        s.write_all(reply)?;
    }
    s.shutdown(Shutdown::Write)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    std::io::copy(s, &mut std::io::sink())?;
    Ok(())
}

const CLIENT: &str = r#"<?php
error_reporting(E_ALL);
set_error_handler(function ($no, $str) {
    echo "W[$no]: ", preg_replace('/PID=\d+/', 'PID', $str), "\n";
    return true;
});
mysqli_report(MYSQLI_REPORT_OFF);
for ($i = 0; $i < {CASES}; $i++) {
    echo "case $i\n";
    $m = mysqli_init();
    $m->options(MYSQLI_OPT_INT_AND_FLOAT_NATIVE, $i % 2);
    if (!$m->real_connect('127.0.0.1', 'user', 'secret', '', {PORT})) {
        echo json_encode([mysqli_connect_errno(), bin2hex(mysqli_connect_error())]), "\n";
        continue;
    }
    echo json_encode([bin2hex($m->server_info), $m->thread_id, $m->server_version]), "\n";
    $r = $m->query('SELECT', $i % 3 ? MYSQLI_STORE_RESULT : MYSQLI_USE_RESULT);
    if ($r instanceof mysqli_result) {
        foreach ($r->fetch_fields() as $f) {
            echo bin2hex(serialize($f)), "\n";
        }
        for ($n = 0; $n < 10 && ($row = $r->fetch_assoc()); $n++) {
            echo bin2hex(serialize($row)), "\n";
        }
        $r->free();
    } else {
        var_dump($r);
    }
    echo json_encode([$m->errno, bin2hex($m->error), $m->sqlstate, $m->affected_rows, $m->warning_count]), "\n";
    $m->close();
}
"#;

/// A server with one of `cases` per connection, and the client's script.
fn start(cases: Vec<Replies>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("bound").port();
    let src = CLIENT
        .replace("{CASES}", &cases.len().to_string())
        .replace("{PORT}", &port.to_string());
    // Ends with the test process.
    std::thread::spawn(move || {
        for replies in cases.iter().cycle() {
            let Ok((mut s, _)) = listener.accept() else {
                return;
            };
            // The client may hang up at any time.
            let _ = serve(&mut s, replies);
        }
    });
    src
}

/// php, then rhp, meet each of `cases`.
fn check(name: &str, cases: Vec<Replies>) {
    if !php_available()
        || run_php(b"<?php echo (int) extension_loaded('mysqli');").as_deref() != Ok(b"1")
    {
        eprintln!("[{name}] no php with mysqli built in, skipping");
        return;
    }
    if let Some(why) = diff_source(start(cases).as_bytes()).failure() {
        panic!("[{name}] {why}");
    }
}

#[test]
fn a_whole_result() {
    let case = vec![greeting(), ok(2), result()];
    let out = vec![case; 6];
    check("a_whole_result", out);
}

#[test]
fn replies_cut_short() {
    let mut cases = Vec::new();
    let (greeting, ok, result) = (greeting(), ok(2), result());
    for cut in (0..greeting.len()).step_by(7) {
        cases.push(vec![greeting[..cut].to_vec()]);
    }
    for cut in 0..ok.len() {
        cases.push(vec![greeting.clone(), ok[..cut].to_vec()]);
    }
    for cut in (0..result.len()).step_by(3) {
        cases.push(vec![greeting.clone(), ok.clone(), result[..cut].to_vec()]);
    }
    check("replies_cut_short", cases);
}

#[test]
fn errors_and_odd_packets() {
    let after_connect: [&[u8]; 9] = [
        b"\xFF\x28\x04#42000You have an error",
        b"\xFF\x28\x04no sqlstate",
        b"\xFF\x28\x04#42",
        b"\xFF",
        // An OK whose message is longer than the packet.
        b"\x00\x00\x00\x02\x00\x00\x00\xF0abc",
        // More columns than follow.
        b"\xFC\xFF\xFF",
        // LOCAL INFILE of a client that did not allow it.
        b"\xFB/etc/hosts",
        b"\x05",
        b"",
    ];
    let mut cases: Vec<Replies> = after_connect
        .iter()
        .map(|p| vec![greeting(), ok(2), packet(1, p)])
        .collect();
    let on_auth: [&[u8]; 6] = [
        b"\xFF\x15\x04#28000Access denied",
        b"\xFEmysql_native_password",
        b"\xFEunknown_plugin\0abcdefghijklmnopqrst\0",
        b"\xFE",
        b"\x00\x00\x00\x02\x00\x00\x00\xF0abc",
        b"\x07",
    ];
    cases.extend(on_auth.iter().map(|p| vec![greeting(), packet(2, p)]));
    // Rows: a length behind the end, one of eight bytes, an error.
    for row in [
        &b"\x011\x7Fone"[..],
        b"\x011\xFE\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFFone",
        b"\xFF\x28\x04#42000in the rows",
    ] {
        let r = result();
        let at = r
            .windows(6)
            .position(|w| w == b"\x011\x03one")
            .expect("row")
            - 4;
        let reply = [&r[..at], &packet(5, row)].concat();
        cases.push(vec![greeting(), ok(2), reply]);
    }
    check("errors_and_odd_packets", cases);
}

/// Whether a packet has no payload. For a row, php then looks at a byte that
/// nothing wrote (php_mysqlnd_rowp_read), so what it does depends on its heap.
fn has_empty_packet(mut packets: &[u8]) -> bool {
    while let [a, b, c, _, rest @ ..] = packets {
        let len = u32::from_le_bytes([*a, *b, *c, 0]) as usize;
        if len == 0 {
            return true;
        }
        packets = rest.get(len..).unwrap_or_default();
    }
    false
}

/// One byte of a good conversation changed.
fn changed(name: &str, seed: u64, count: usize, which: impl Fn(&mut Rng) -> usize) {
    let mut rng = Rng::new(seed);
    let mut cases = Vec::new();
    for _ in 0..count {
        let mut replies = vec![greeting(), ok(2), result()];
        let reply = &mut replies[which(&mut rng)];
        let at = rng.below(reply.len());
        reply[at] = match rng.below(3) {
            0 => rng.next_u64() as u8,
            1 => reply[at].wrapping_add(1),
            _ => [0, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF][rng.below(6)],
        };
        if !has_empty_packet(reply) {
            cases.push(replies);
        }
    }
    check(name, cases);
}

#[test]
fn changed_bytes_in_the_result() {
    changed("changed_bytes_in_the_result", 1, 400, |_| 2);
}

#[test]
fn changed_bytes_before_the_result() {
    changed("changed_bytes_before_the_result", 2, 100, |r| r.below(2));
}

/// php's hard memory limit ends the process: what `run` says of it.
fn hard_limit(name: &str, ended: Result<Vec<u8>, String>) -> String {
    let e = match ended {
        Ok(out) => panic!("[{name}] no fatal error: {}", String::from_utf8_lossy(&out)),
        Err(e) => e,
    };
    let at = e.find("Hard memory limit");
    let message = &e[at.unwrap_or_else(|| panic!("[{name}] another error: {e}"))..];
    message[..message.find(" in ").unwrap_or(message.len())].to_string()
}

/// What a server sends counts, and so does what it claims: a script ends at
/// the hard memory limit (twice memory_limit) where php does.
#[test]
fn more_than_the_memory_limit() {
    let whole = result();
    let row = [&[0xFC, 0, 0x10][..], &[b'1'; 0x1000], b"\x01x"].concat();
    let mut rows = whole[..whole.len() - 9].to_vec();
    for n in 0..4000u32 {
        rows.extend(packet((8 + n) as u8, &row));
    }
    for (name, reply) in [
        (
            "2^32 - 1 columns",
            packet(1, b"\xFE\xFF\xFF\xFF\xFF\x00\x00\x00\x00"),
        ),
        ("2^24 - 1 columns", packet(1, b"\xFD\xFF\xFF\xFF")),
        ("rows", rows),
    ] {
        // The client stores the result of its second connection.
        let cases = [whole.clone(), reply].map(|r| vec![greeting(), ok(2), r]);
        let set = "<?php\nini_set('memory_limit', '4M'); ini_set('log_errors', '1');";
        let src = start(cases.to_vec()).replacen("<?php", set, 1);
        let rhp = hard_limit(&format!("{name}, rhp"), run_rhp(src.as_bytes()));
        assert!(
            rhp.starts_with("Hard memory limit of 8388608 bytes"),
            "[{name}] {rhp}"
        );
        if php_available()
            && run_php(b"<?php echo (int) extension_loaded('mysqli');").as_deref() == Ok(b"1")
        {
            let php = hard_limit(&format!("{name}, php"), run_php(src.as_bytes()));
            assert_eq!(rhp, php, "[{name}]");
        }
    }
}
