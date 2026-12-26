//! ext/mysqlnd under ext/mysqli and ext/pdo_mysql against php, with a server
//! that this test plays: no MySQL is needed. A server is not trusted, so most
//! replies are broken ones. Skips without a `php` that has both built in.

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

fn field(sequence: u8, name: &[u8], charset: u8, type_: u8) -> Vec<u8> {
    let mut p = b"\x03def\x02db\x01t\x01t".to_vec();
    for _ in 0..2 {
        p.push(name.len() as u8);
        p.extend_from_slice(name);
    }
    p.extend_from_slice(&[12, charset, 0, 11, 0, 0, 0, type_, 1, 0, 0, 0, 0]);
    packet(sequence, &p)
}

/// A result of an int and a string column: three rows.
fn result() -> Vec<u8> {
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

/// Packets in a row, numbered from 1.
fn numbered(payloads: &[Vec<u8>]) -> Vec<u8> {
    let packets = payloads.iter().enumerate();
    let packets = packets.map(|(n, p)| packet((n + 1) as u8, p));
    packets.collect::<Vec<_>>().concat()
}

fn field_payload(name: &[u8], type_: u8) -> Vec<u8> {
    field(0, name, 63, type_)[4..].to_vec()
}

const EOF: [u8; 5] = [0xFE, 0, 0, 2, 0];

/// The types of the columns of [`rows_of_a_statement`]: every form a binary value has.
const COLUMNS: [u8; 14] = [1, 2, 3, 8, 9, 13, 4, 5, 10, 11, 12, 16, 246, 253];

/// The answer to a prepare: one parameter, [`COLUMNS`].
fn prepared() -> Vec<u8> {
    let columns = COLUMNS.len() as u8;
    let ok = [0, 7, 0, 0, 0, columns, 0, 1, 0, 0, 0, 0].to_vec();
    let mut p = vec![ok, field_payload(b"?", 253), EOF.to_vec()];
    p.extend(COLUMNS.iter().map(|t| field_payload(&[b'a' + t % 26], *t)));
    p.push(EOF.to_vec());
    numbered(&p)
}

/// Two rows of values, and one of NULLs between them.
fn rows_of_a_statement() -> Vec<Vec<u8>> {
    let mut values = vec![
        vec![0x81],
        vec![0x39, 0x30],
        vec![0xFF, 0xFF, 0xFF, 0xFF],
        vec![1, 2, 3, 4, 5, 6, 7, 8],
        vec![1, 0, 0, 0],
        vec![0xE8, 7],
        1.1f32.to_le_bytes().to_vec(),
        (-0.1f64).to_le_bytes().to_vec(),
        vec![4, 0xE8, 7, 2, 29],
        vec![12, 1, 2, 0, 0, 0, 3, 4, 5, 6, 0, 0, 0],
        vec![11, 0xE8, 7, 2, 29, 1, 2, 3, 0x40, 0xE2, 1, 0],
        vec![2, 1, 0xFF],
        b"\x051.250".to_vec(),
        b"\x03abc".to_vec(),
    ];
    let row = |bitmap: [u8; 2], values: &[Vec<u8>]| {
        [vec![0, bitmap[0], bitmap[1]], values.concat()].concat()
    };
    let first = row([0, 0], &values);
    // Dates and times without what is zero.
    (values[8], values[9], values[10]) = (
        vec![0],
        vec![8, 0, 0, 0, 0, 0, 1, 2, 3],
        vec![7, 0xE8, 7, 1, 1, 0, 0, 1],
    );
    vec![first, row([0xFC, 0xFF], &[]), row([0, 0], &values)]
}

/// The answer to an execute, with `rows`.
fn executed(rows: Vec<Vec<u8>>) -> Vec<u8> {
    let mut p = vec![vec![COLUMNS.len() as u8]];
    p.extend(COLUMNS.iter().map(|t| field_payload(&[b'a' + t % 26], *t)));
    p.push(EOF.to_vec());
    p.extend(rows);
    p.push(EOF.to_vec());
    numbered(&p)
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

/// The same with a statement, whose rows are read in each of the ways.
const STATEMENT_CLIENT: &str = r#"<?php
error_reporting(E_ALL);
set_error_handler(function ($no, $str) {
    echo "W[$no]: ", preg_replace('/PID=\d+/', 'PID', $str), "\n";
    return true;
});
mysqli_report(MYSQLI_REPORT_OFF);
function state($s) {
    echo json_encode([$s->errno, bin2hex($s->error), $s->sqlstate, $s->affected_rows, $s->num_rows, $s->field_count, $s->param_count, $s->id]), "\n";
}
for ($i = 0; $i < {CASES}; $i++) {
    echo "case $i\n";
    $m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
    if (!$m) {
        continue;
    }
    // With 4, php reads through a null pointer when the rows cannot be stored.
    $way = $i % {WAYS};
    if ($s = $m->prepare('SELECT')) {
        state($s);
        $s->attr_set(MYSQLI_STMT_ATTR_CURSOR_TYPE, $way > 2 ? MYSQLI_CURSOR_TYPE_READ_ONLY : 0);
        if ($s->param_count == 1) {
            $v = 'x';
            $s->bind_param('s', $v);
        }
        var_dump($s->execute());
        state($s);
        if ($way % 3 == 0) {
            if ($r = $s->get_result()) {
                while ($row = $r->fetch_row()) {
                    echo bin2hex(serialize($row)), "\n";
                }
            }
        } elseif ($s->field_count > 0 && $s->field_count < 1000) {
            if ($way == 1) {
                var_dump($s->store_result());
            }
            $row = array_fill(0, $s->field_count, null);
            $s->bind_result(...$row);
            for ($n = 0; $n < 10 && $s->fetch(); $n++) {
                echo bin2hex(serialize(array_map(fn ($v) => $v, $row))), "\n";
            }
        }
        state($s);
        var_dump($s->close());
    }
    echo json_encode([$m->errno, bin2hex($m->error), $m->sqlstate, $m->affected_rows, $m->warning_count]), "\n";
    $m->close();
}
"#;

/// PDO, where the query has its values (`{EMULATE}`) or the server has them.
const PDO_CLIENT: &str = r#"<?php
error_reporting(E_ALL);
set_error_handler(function ($no, $str) {
    echo "W[$no]: ", preg_replace('/PID=\d+/', 'PID', $str), "\n";
    return true;
});
function attempt($f) {
    try {
        echo bin2hex(serialize($r = $f())), "\n";
        return $r;
    } catch (Throwable $e) {
        do {
            echo get_class($e), ' ', bin2hex($e->getMessage()), ' ', bin2hex($e->getCode()), "\n";
        } while ($e = $e->getPrevious());
    }
}
for ($i = 0; $i < {CASES}; $i++) {
    echo "case $i\n";
    $db = $st = null;
    attempt(function () use (&$db, $i) {
        $db = new PDO('mysql:host=127.0.0.1;port={PORT}', 'user', 'secret', [
            PDO::ATTR_EMULATE_PREPARES => {EMULATE},
            PDO::ATTR_ERRMODE => $i % 3,
            PDO::ATTR_STRINGIFY_FETCHES => $i % 5 == 0,
            Pdo\Mysql::ATTR_USE_BUFFERED_QUERY => $i % 2,
        ]);
    });
    if (!$db) {
        continue;
    }
    attempt(function () use ($db, &$st) { $st = $db->prepare('SELECT ?'); });
    if ($st) {
        attempt(fn () => $st->execute(['x']));
        attempt(fn () => [$st->columnCount(), $st->rowCount()]);
        for ($n = 0; $n < min(20, $st->columnCount()); $n++) {
            attempt(fn () => $st->getColumnMeta($n));
        }
        for ($n = 0; $n < 10 && attempt(fn () => $st->fetch(PDO::FETCH_NUM)); $n++);
        attempt(fn () => $st->nextRowset());
        attempt(fn () => $st->errorInfo());
        $i % 4 or attempt(fn () => $st->closeCursor());
    }
    attempt(fn () => $db->errorInfo());
}
"#;

/// A server with one of `cases` per connection, and the client's script.
fn start(client: &str, cases: Vec<Replies>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("bound").port();
    let src = client
        .replace("{CASES}", &cases.len().to_string())
        .replace("{WAYS}", "4")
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
fn check(name: &str, client: &str, cases: Vec<Replies>) {
    check_script(name, &start(client, cases));
}

fn check_script(name: &str, src: &str) {
    if !php_available()
        || run_php(
            b"<?php echo (int) (extension_loaded('mysqli') && extension_loaded('pdo_mysql'));",
        )
        .as_deref()
            != Ok(b"1")
    {
        eprintln!("[{name}] no php with mysqli and pdo_mysql built in, skipping");
        return;
    }
    if let Some(why) = diff_source(src.as_bytes()).failure() {
        panic!("[{name}] {why}");
    }
}

#[test]
fn a_whole_result() {
    let case = vec![greeting(), ok(2), result()];
    let out = vec![case; 6];
    check("a_whole_result", CLIENT, out);
}

/// Arguments the C narrows or parses itself, and an option that is too late.
#[test]
fn arguments_of_an_open_result() {
    let client = r#"<?php
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
// The size of the buffer is taken when the connection opens.
var_dump($m->options(MYSQLI_OPT_NET_READ_BUFFER_SIZE, 0));
$r = $m->query('SELECT');
foreach ([1, 4294967296, 4294967297, 99, -1] as $n) {
    foreach (['field_seek', 'fetch_field_direct'] as $f) {
        try {
            echo $n, ' ', json_encode($r->$f($n)), ' ', $r->current_field, "\n";
        } catch (ValueError $e) {
            echo $n, ' ', $e->getMessage(), "\n";
        }
    }
}
foreach ([[], 'Nope', 'Iterator'] as $class) {
    try {
        mysqli_fetch_object($r, $class);
    } catch (Error $e) {
        echo get_class($e), ' ', $e->getMessage(), "\n";
    }
}
var_dump($r->fetch_row());
$r->free();
$m->close();
"#;
    let case = vec![greeting(), ok(2), result()];
    check("arguments_of_an_open_result", client, vec![case]);
}

/// ext/mysqli/tests/gh9590.phpt, which skips where the limit on open files
/// cannot be set (php refuses to raise it on macOS).
#[test]
fn a_poll_beyond_fd_setsize() {
    let client = r#"<?php
for ($i = 0; $i < 1030; $i++) {
    $fds[] = @fopen(PHP_BINARY, 'r');
}
if (!end($fds)) {
    exit("not enough open files\n");
}
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
var_dump($m->query('SELECT', MYSQLI_ASYNC));
$read = [$m];
$error = $reject = [];
set_error_handler(function ($no, $str) {
    echo preg_replace('/high as \d+/', 'high as N', $str), "\n";
});
var_dump(mysqli_poll($read, $error, $reject, 0, 1000), count($read));
"#;
    let case = vec![greeting(), ok(2), result()];
    check("a_poll_beyond_fd_setsize", client, vec![case]);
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
    check("replies_cut_short", CLIENT, cases);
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
    check("errors_and_odd_packets", CLIENT, cases);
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
fn changed(
    name: &str,
    client: &str,
    seed: u64,
    count: usize,
    good: &Replies,
    which: impl Fn(&mut Rng) -> (usize, usize),
) {
    check(name, client, changes(seed, count, good, which));
}

/// `which` picks the reply and the first byte that may change.
fn changes(
    seed: u64,
    count: usize,
    good: &Replies,
    which: impl Fn(&mut Rng) -> (usize, usize),
) -> Vec<Replies> {
    let mut rng = Rng::new(seed);
    let mut cases = Vec::new();
    for _ in 0..count {
        let mut replies = good.clone();
        let (n, from) = which(&mut rng);
        let reply = &mut replies[n];
        let at = from + rng.below(reply.len() - from);
        reply[at] = match rng.below(3) {
            0 => rng.next_u64() as u8,
            1 => reply[at].wrapping_add(1),
            _ => [0, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF][rng.below(6)],
        };
        if !has_empty_packet(reply) {
            cases.push(replies);
        }
    }
    cases
}

#[test]
fn changed_bytes_in_the_result() {
    let good = vec![greeting(), ok(2), result()];
    changed("changed_bytes_in_the_result", CLIENT, 1, 400, &good, |_| {
        (2, 0)
    });
}

#[test]
fn changed_bytes_before_the_result() {
    let good = vec![greeting(), ok(2), result()];
    let name = "changed_bytes_before_the_result";
    changed(name, CLIENT, 2, 100, &good, |r| (r.below(2), 0));
}

/// Connects, prepares and executes; the close gets no answer.
fn statement() -> Replies {
    vec![
        greeting(),
        ok(2),
        prepared(),
        executed(rows_of_a_statement()),
    ]
}

#[test]
fn a_statement() {
    check("a_statement", STATEMENT_CLIENT, vec![statement(); 15]);
}

/// Where the rows begin in [`executed`]. When php cannot read the packet in
/// front of them it zeroes the statement, and reads through its null pointers.
fn rows_at() -> usize {
    executed(Vec::new()).len() - packet(0, &EOF).len()
}

#[test]
fn a_statement_cut_short() {
    let good = statement();
    let mut cases = Vec::new();
    for (n, from) in [(2, 0), (3, rows_at())] {
        for cut in (from..good[n].len()).step_by(5) {
            cases.push([&good[..n], &[good[n][..cut].to_vec()]].concat());
        }
    }
    check("a_statement_cut_short", STATEMENT_CLIENT, cases);
}

/// Rows whose values end behind the packet, whole packets that are wrong.
#[test]
fn a_statement_with_odd_packets() {
    let mut cases: Vec<Replies> = Vec::new();
    let first = &rows_of_a_statement()[0];
    for cut in 3..first.len() {
        for _ in 0..4 {
            let reply = executed(vec![first[..cut].to_vec()]);
            cases.push([&statement()[..3], &[reply]].concat());
        }
    }
    let odd: [&[u8]; 7] = [
        b"\xFF\x28\x04#42000You have an error",
        b"\xFF",
        b"\x00\x03\x05\x02\x00\x00\x00",
        b"\x00\x07\x00\x00\x00\xFF\xFF\xFF\xFF\x00\x00\x00",
        b"\x00\x07\x00\x00",
        b"\xFB/etc/hosts",
        b"\x05",
    ];
    for n in [2, 3] {
        for p in odd {
            for _ in 0..4 {
                cases.push([&statement()[..n], &[packet(1, p)]].concat());
            }
        }
    }
    check("a_statement_with_odd_packets", STATEMENT_CLIENT, cases);
}

#[test]
fn changed_bytes_in_a_statement() {
    let name = "changed_bytes_in_a_statement";
    changed(name, STATEMENT_CLIENT, 3, 600, &statement(), |r| {
        [(2, 0), (3, rows_at())][r.below(2)]
    });
}

/// A cursor: a fetch asks for one row, get_result for all of them.
#[test]
fn a_cursor() {
    const CURSOR_EXISTS: u8 = 0x40;
    const LAST_ROW_SENT: u8 = 0x80;
    let eof = |status| [0xFE, 0, 0, 2 | status, 0].to_vec();
    let columns = executed(Vec::new());
    let mut open = columns[..rows_at()].to_vec();
    let status = open.len() - 2;
    open[status] |= CURSOR_EXISTS;
    let good = [&statement()[..3], &[open]].concat();

    let mut one_by_one = good.clone();
    one_by_one.extend(
        rows_of_a_statement()
            .into_iter()
            .map(|r| numbered(&[r, eof(CURSOR_EXISTS)])),
    );
    one_by_one.push(numbered(&[eof(LAST_ROW_SENT)]));
    let mut at_once = rows_of_a_statement();
    at_once.push(eof(LAST_ROW_SENT));
    let at_once = [&good[..], &[numbered(&at_once)]].concat();
    // An error, a row without its end, nothing at all.
    let mut odd = Vec::new();
    for reply in [
        packet(1, b"\xFF\x28\x04#42000You have an error"),
        packet(1, &rows_of_a_statement()[0]),
        packet(1, &[0, 0]),
        Vec::new(),
    ] {
        odd.push([&one_by_one[..5], &[reply]].concat());
    }
    // The fifth of the ways reads through the cursor, the fourth stores.
    let mut cases = vec![one_by_one.clone(); 3];
    cases.extend([at_once, one_by_one.clone()]);
    for replies in odd {
        cases.extend(vec![one_by_one.clone(); 4]);
        cases.push(replies);
    }
    let src = start(STATEMENT_CLIENT, cases).replace("$i % 4", "$i % 5");
    check_script("a_cursor", &src);
}

/// The replies that php cannot take: rhp has to come to the end of them all.
#[test]
fn a_statement_survives_any_server() {
    let good = statement();
    let mut cases = changes(4, 600, &good, |r| (r.below(4), 0));
    for cut in 0..good[3].len() {
        cases.push([&good[..3], &[good[3][..cut].to_vec()]].concat());
    }
    let count = cases.len();
    let src = start(STATEMENT_CLIENT, cases).replace("$i % 4", "$i % 5");
    let out = run_rhp(src.as_bytes()).expect("no crash");
    let out = String::from_utf8_lossy(&out);
    assert_eq!(out.matches("case ").count(), count);
}

/// PHP code that runs in the middle of an execute or a fetch and uses the
/// same statement. php crashes on some of these; rhp has to go on.
const CALLBACK_CLIENT: &str = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
class T { function __construct(public $f) {} function __toString(): string { ($this->f)(); return 'v'; } }
class D { function __construct(public $f) {} function __destruct() { ($this->f)(); } }
$actions = [
    fn ($m, $s) => $s->close(),
    fn ($m, $s) => $s->execute(),
    fn ($m, $s) => $s->prepare('SELECT'),
    fn ($m, $s) => $s->reset(),
    fn ($m, $s) => $s->bind_param('s', $m),
    fn ($m, $s) => $s->free_result(),
    fn ($m, $s) => $s->fetch(),
    fn ($m, $s) => $m->close(),
    fn ($m, $s) => $m->query('SELECT 1'),
    fn ($m, $s) => throw new Exception('thrown'),
];
for ($i = 0; $i < {CASES}; $i++) {
    echo "case $i\n";
    $m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
    $s = $m->prepare('SELECT');
    $n = 0;
    $f = function () use ($m, $s, $actions, $i, &$n) {
        if (!$n++) {
            echo "called\n";
            $actions[intdiv($i, 3)]($m, $s);
        }
    };
    try {
        $v = $i % 3 == 0 ? new T($f) : 'x';
        $s->bind_param('s', $v);
        $s->execute();
        if ($i % 3 == 1) {
            $s->store_result();
        }
        $row = array_fill(0, 14, $i % 3 ? new D($f) : 0);
        $s->bind_result(...$row);
        while ($s->fetch());
        $s->close();
    } catch (Throwable $e) {
        echo get_class($e), "\n";
    }
    // The closures keep both alive, and the server waits for the end.
    try {
        $m->close();
    } catch (Error) {
    }
}
"#;

#[test]
fn a_statement_used_by_its_callbacks() {
    let count = 30;
    let mut replies = statement();
    replies.extend(vec![prepared(), executed(rows_of_a_statement())]);
    let out = run_rhp(start(CALLBACK_CLIENT, vec![replies; count]).as_bytes()).expect("no crash");
    let out = String::from_utf8_lossy(&out);
    assert_eq!(out.matches("case ").count(), count);
    assert_eq!(out.matches("called").count(), count);
}

fn pdo(emulate: &str) -> String {
    PDO_CLIENT.replace("{EMULATE}", emulate)
}

#[test]
fn pdo_whole_results() {
    let query = vec![greeting(), ok(2), result()];
    check("pdo_query", &pdo("true"), vec![query; 12]);
    check("pdo_statement", &pdo("false"), vec![statement(); 12]);
}

/// More results than one, with the replies that a statement's are.
#[test]
fn pdo_results_in_a_row() {
    let more = |r: Vec<u8>| {
        let mut r = r;
        let status = r.len() - 2;
        r[status] |= 8;
        r
    };
    let mut results = more(result());
    // The packets of the second result begin at 1 again.
    results.extend(result());
    let query = vec![greeting(), ok(2), results];
    check("pdo_query_results", &pdo("true"), vec![query; 12]);
    let mut results = more(executed(rows_of_a_statement()));
    results.extend(executed(rows_of_a_statement()));
    let good = [&statement()[..3], &[results]].concat();
    check("pdo_statement_results", &pdo("false"), vec![good; 12]);
}

#[test]
fn pdo_odd_packets() {
    let odd: [&[u8]; 8] = [
        b"\xFF\x28\x04#42000You have an error \xE9",
        b"\xFF\x0F\x05#HY000not in the prepared statement protocol",
        b"\xFF",
        b"\x00\x03\x05\x02\x00\x00\x00",
        b"\x00\x00\x00\x02\x00\x00\x00\xF0abc",
        b"\xFC\xFF\xFF",
        b"\xFB/etc/hosts",
        b"\x05",
    ];
    let query = vec![greeting(), ok(2), result()];
    let mut cases = Vec::new();
    for good in [&query, &query, &statement()] {
        for p in odd {
            for _ in 0..2 {
                cases.push([&good[..2], &[packet(1, p)]].concat());
            }
        }
    }
    check("pdo_odd_packets_to_a_query", &pdo("true"), cases.clone());
    // What cannot be prepared goes as a query.
    for replies in &mut cases {
        replies.push(result());
    }
    check("pdo_odd_packets_to_a_prepare", &pdo("false"), cases);
    let mut cases = Vec::new();
    for p in odd {
        for _ in 0..3 {
            cases.push([&statement()[..3], &[packet(1, p)]].concat());
        }
    }
    check("pdo_odd_packets_to_an_execute", &pdo("false"), cases);
}

#[test]
fn pdo_changed_bytes() {
    let query = vec![greeting(), ok(2), result()];
    changed("pdo_query_bytes", &pdo("true"), 5, 400, &query, |_| (2, 0));
    let name = "pdo_statement_bytes";
    changed(name, &pdo("false"), 6, 400, &statement(), |r| {
        [(2, 0), (3, rows_at())][r.below(2)]
    });
}

#[test]
fn pdo_survives_any_server() {
    let query = vec![greeting(), ok(2), result()];
    for (emulate, good) in [("true", query), ("false", statement())] {
        let cases = changes(7, 600, &good, |r| (r.below(good.len()), 0));
        let count = cases.len();
        let out = run_rhp(start(&pdo(emulate), cases).as_bytes()).expect("no crash");
        let out = String::from_utf8_lossy(&out);
        assert_eq!(out.matches("case ").count(), count);
    }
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
    let query = vec![greeting(), ok(2), whole.clone()];
    let mut row = rows_of_a_statement()[0].clone();
    row.truncate(row.len() - 4);
    row.extend([&[0xFC, 0, 0x10][..], &[b'1'; 0x1000]].concat());
    let columns = packet(1, b"\xFE\xFF\xFF\xFF\xFF\x00\x00\x00\x00");
    for (name, client, good, reply) in [
        ("2^32 - 1 columns", CLIENT, &query, columns.clone()),
        (
            "2^24 - 1 columns",
            CLIENT,
            &query,
            packet(1, b"\xFD\xFF\xFF\xFF"),
        ),
        ("rows", CLIENT, &query, rows),
        (
            "2^32 - 1 columns of a statement",
            STATEMENT_CLIENT,
            &statement(),
            columns,
        ),
        (
            "rows of a statement",
            STATEMENT_CLIENT,
            &statement(),
            executed(vec![row; 4000]),
        ),
    ] {
        // The client stores the result of its second connection.
        let last = good.len() - 1;
        let cases = [good.clone(), [&good[..last], &[reply]].concat()];
        let set = "<?php\nini_set('memory_limit', '4M'); ini_set('log_errors', '1');";
        let src = start(client, cases.to_vec()).replacen("<?php", set, 1);
        let rhp = hard_limit(&format!("{name}, rhp"), run_rhp(src.as_bytes()));
        assert!(
            rhp.starts_with("Hard memory limit of 8388608 bytes"),
            "[{name}] {rhp}"
        );
        if php_available()
            && run_php(
                b"<?php echo (int) (extension_loaded('mysqli') && extension_loaded('pdo_mysql'));",
            )
            .as_deref()
                == Ok(b"1")
        {
            let php = hard_limit(&format!("{name}, php"), run_php(src.as_bytes()));
            assert_eq!(rhp, php, "[{name}]");
        }
    }
}

/// The answers of caching_sha2_password: the second byte is a status, and the
/// C takes 0xFF and 0xFE there for an error and a switch without a method.
#[test]
fn answers_of_caching_sha2() {
    let at = greeting()
        .windows(21)
        .position(|w| w == b"mysql_native_password")
        .expect("the method");
    let hello = packet(
        0,
        &[&greeting()[4..at], b"caching_sha2_password\0"].concat(),
    );
    let cases = [3, 7, 0xFE, 0xFF].map(|status| {
        let answer = [packet(2, &[1, status]), ok(3)].concat();
        vec![hello.clone(), answer, result()]
    });
    check("answers_of_caching_sha2", CLIENT, cases.to_vec());
}

/// php takes these for C strings and numbers.
#[test]
fn strings_with_a_nul() {
    let client = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
var_dump($m->server_info, $m->server_version);
$m->query('INSERT');
var_dump(bin2hex($m->info), bin2hex(mysqli_info($m)));
$m->query('FAIL');
var_dump(bin2hex($m->sqlstate), bin2hex(mysqli_sqlstate($m)), bin2hex($m->error_list[0]['sqlstate']));
mysqli_report(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT);
try {
    $m->query('FAIL');
} catch (mysqli_sql_exception $e) {
    var_dump(bin2hex($e->getSqlState()), bin2hex($e->getMessage()));
}
"#;
    let error = packet(1, b"\xFF\x28\x04#42\x0000no\0thing");
    let mut cases = Vec::new();
    for version in [&b"8.4.\t3"[..], b"8.+4.-1", b" x.4.5", b"8..5"] {
        let hello = packet(0, &[b"\x0a", version, &greeting()[11..]].concat());
        let info = packet(1, b"\x00\x00\x00\x02\x00\x00\x00\x0bRows\0hidden");
        cases.push(vec![hello, ok(2), info, error.clone(), error.clone()]);
    }
    for case in cases {
        check("strings_with_a_nul", client, vec![case]);
    }
}

/// The keys of a row with very many columns, in a time that grows with them.
#[test]
fn very_many_columns() {
    let count = 60_000u32;
    let mut packets = vec![[&[0xFD], &count.to_le_bytes()[..3]].concat()];
    packets.extend((0..count).map(|n| field_payload(format!("c{n}").as_bytes(), 253)));
    packets.push(EOF.to_vec());
    packets.push(b"\x01v".repeat(count as usize));
    packets.push(EOF.to_vec());
    let client = r#"<?php
ini_set('memory_limit', '1G');
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
$r = $m->query('SELECT');
$start = microtime(true);
$row = $r->fetch_array();
var_dump(count($row), microtime(true) - $start < 5);
"#;
    let case = vec![greeting(), ok(2), numbered(&packets)];
    check("very_many_columns", client, vec![case]);
}

/// A persistent connection says goodbye when its thread ends, also when an
/// object of a reference cycle held it.
#[test]
fn a_persistent_connection_in_a_cycle_quits() {
    for hold in ["$db", "$db->query('SELECT')"] {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("bound").port();
        let src = format!(
            "<?php $db = new PDO('mysql:host=127.0.0.1;port={port}', 'user', 'secret', \
             [PDO::ATTR_PERSISTENT => true]);
             $o = new stdClass; $o->self = $o; $o->held = {hold}; echo 'done';"
        );
        let client = std::thread::spawn(move || run_rhp(src.as_bytes()));
        let (mut s, _) = listener.accept().expect("a client");
        s.write_all(&greeting()).expect("sent");
        assert!(read_packet(&mut s), "the login");
        s.write_all(&ok(2)).expect("sent");
        if hold != "$db" {
            assert!(read_packet(&mut s), "the query");
            s.write_all(&result()).expect("sent");
        }
        let mut rest = Vec::new();
        s.read_to_end(&mut rest).expect("the end");
        assert_eq!(
            client.join().expect("no panic").as_deref(),
            Ok(&b"done"[..])
        );
        assert_eq!(rest, packet(0, b"\x01"), "COM_QUIT, held by {hold}");
    }
}

/// The answer to a change of the user asks for the authentication of 3.23, or
/// is cut short.
#[test]
fn answers_to_change_user() {
    let client = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
set_error_handler(fn ($n, $text) => print "$text\n");
var_dump($m->change_user('user', 'secret', 'db'), $m->errno, $m->error);
var_dump($m->query('SELECT'), $m->errno, $m->error);
"#;
    let cases = [
        &b"\xFE"[..],
        b"\xFF",
        b"\0",
        b"\xFEno_nul",
        b"\xFEunknown\0abc",
    ]
    .map(|answer| vec![greeting(), ok(2), packet(1, answer), result()]);
    for case in cases {
        check("answers_to_change_user", client, vec![case]);
    }
}

/// An EOF packet too short for the warnings and the status leaves those of the
/// packet before, also of the row before when a cursor gives one at a time.
#[test]
fn a_short_eof_of_a_cursor() {
    let client = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
$s = $m->prepare('SELECT ?');
$s->attr_set(MYSQLI_STMT_ATTR_CURSOR_TYPE, MYSQLI_CURSOR_TYPE_READ_ONLY);
$v = 1;
$s->bind_param('i', $v);
var_dump($s->execute());
$row = array_fill(0, $s->field_count, null);
$s->bind_result(...$row);
for ($i = 0; $i < 3; $i++) {
    var_dump($s->fetch(), $m->warning_count, $m->more_results());
}
"#;
    let mut columns = vec![vec![COLUMNS.len() as u8]];
    columns.extend(COLUMNS.iter().map(|t| field_payload(&[b'a' + t % 26], *t)));
    // SERVER_STATUS_CURSOR_EXISTS
    columns.push(vec![0xFE, 0, 0, 0x42, 0]);
    let row = rows_of_a_statement()[0].clone();
    let mut cases = Vec::new();
    for short in [&b"\xFE"[..], b"\xFE\0\0\x82", b"\xFE\0\0\x82\0"] {
        let fetched = numbered(&[row.clone(), vec![0xFE, 3, 0, 0x42, 0]]);
        cases.push(vec![
            greeting(),
            ok(2),
            prepared(),
            numbered(&columns),
            fetched,
            numbered(&[short.to_vec()]),
        ]);
    }
    for case in cases {
        check("a_short_eof_of_a_cursor", client, vec![case]);
    }
}

/// The handler of a warning about a packet uses the connection: the failure
/// sets the error after it.
#[test]
fn a_handler_that_uses_the_connection() {
    let client = r#"<?php
mysqli_report(MYSQLI_REPORT_OFF);
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
set_error_handler(function ($n, $text) use ($m) {
    static $deep = false;
    echo preg_replace('/PID=\d+/', 'PID', $text), "\n";
    if (!$deep) {
        $deep = true;
        var_dump($m->query('AGAIN'), $m->errno, $m->next_result(), $m->errno);
        $deep = false;
    }
    return true;
});
var_dump($m->query('SELECT'), $m->errno, $m->error, count($m->error_list));
var_dump($m->query('SELECT'), $m->errno, $m->error, count($m->error_list));
"#;
    let cases = [
        packet(9, b"\x02"),
        packet(1, b"\x02\x03"),
        packet(1, b"\0\x01"),
    ]
    .map(|broken| vec![greeting(), ok(2), broken, result(), result()]);
    for case in cases {
        check("a_handler_that_uses_the_connection", client, vec![case]);
    }
}

/// The server asks for a file without a name; and the numbers of resources
/// that connections use up, one that is refused too.
#[test]
fn an_empty_file_name_and_resource_ids() {
    let client = r#"<?php
function id() {
    static $first = 0;
    $id = (int) fopen('php://memory', 'r');
    $first = $first ?: $id;
    echo 'resource ', $id - $first, "\n";
}
id();
$options = [Pdo\Mysql::ATTR_LOCAL_INFILE => true];
$db = new PDO('mysql:host=127.0.0.1;port={PORT}', 'user', 'secret', $options);
id();
try {
    $db->exec('LOAD');
} catch (Throwable $e) {
    do {
        echo get_class($e), ' ', $e->getMessage(), "\n";
    } while ($e = $e->getPrevious());
}
echo json_encode($db->errorInfo()), "\n";
id();
mysqli_report(MYSQLI_REPORT_OFF);
@mysqli_connect('127.0.0.1', 'user', 'secret', '', 1);
id();
@mysqli_connect('localhost', 'user', 'secret', '', 1, '/nonexistent/socket');
id();
"#;
    let refused = packet(3, b"\xFF\x28\x04#42000no file");
    let case = vec![greeting(), ok(2), packet(1, b"\xFB"), refused];
    check("an_empty_file_name", client, vec![case]);
}

/// The files a server asks for, the directory it may ask them from and the
/// server's key are streams: which warnings an open gives, and the numbers
/// of the resources it uses up.
#[test]
fn streams_that_a_connection_opens() {
    let names: [&[u8]; 9] = [
        b"data:text/plain,a",
        b"nowrap://x",
        b"php://memory",
        b"php://filter/read=nofilter/resource=data:,abc",
        b"compress.zlib:///nonexistent",
        b"glob:///nonexistent/*",
        b"http://127.0.0.1:1/x",
        b"ftp://127.0.0.1:1/x",
        b"ww://ok",
    ];
    let client = r#"<?php
error_reporting(E_ALL);
set_error_handler(function ($no, $str) {
    echo "W[$no]: $str\n";
    return true;
});
mysqli_report(MYSQLI_REPORT_OFF);
class W {
    public $context;
    private $read = 0;
    function stream_open($p, $mode, $options) {
        echo "open $p $mode $options ", gettype($this->context), "\n";
        return $p != 'ww://fail';
    }
    function stream_read($n) { return $this->read++ ? '' : 'row'; }
    function stream_eof() { return $this->read > 1; }
    function stream_stat() { return []; }
    function stream_close() { echo "close\n"; }
    function dir_opendir($p, $options) {
        echo "opendir $p $options ", gettype($this->context), "\n";
        return $p != 'ww://fail';
    }
    function dir_closedir() { echo "closedir\n"; }
}
stream_wrapper_register('ww', 'W');
function id() {
    static $last = 0;
    $id = (int) fopen('php://memory', 'r');
    echo 'resources ', $last ? $id - $last : 0, "\n";
    $last = $id;
}
id();
$dirs = ['/', '/nonexistent', 'data:,x', 'nowrap://x', 'php://memory', 'glob:///*',
    'http://127.0.0.1:1/', 'file:///', 'compress.zlib://x', 'ww://ok', 'ww://fail'];
$keys = ['/nonexistent', 'nowrap://x', 'data:,abc', 'http://127.0.0.1:1/', 'ww://ok', 'ww://fail'];
for ($i = 0; $i < {CASES}; $i++) {
    if ($i < 9) {
        $options = [Pdo\Mysql::ATTR_LOCAL_INFILE => true, PDO::ATTR_ERRMODE => PDO::ERRMODE_SILENT];
        $m = new PDO('mysql:host=127.0.0.1;port={PORT}', 'user', 'secret', $options);
        var_dump($m->exec('LOAD'));
        echo json_encode($m->errorInfo()), "\n";
        $m = null;
        id();
        continue;
    }
    $m = mysqli_init();
    if ($dir = array_shift($dirs)) {
        echo "directory $dir\n";
        $m->options(MYSQLI_OPT_LOAD_DATA_LOCAL_DIR, $dir);
    } else {
        echo 'key ', $key = array_shift($keys), "\n";
        $m->options(MYSQLI_SERVER_PUBLIC_KEY, $key);
    }
    if ($m->real_connect('127.0.0.1', 'user', 'secret', '', {PORT})) {
        var_dump($m->query('LOAD'));
        echo json_encode([$m->errno, $m->error]), "\n";
    } else {
        echo json_encode([$m->connect_errno, $m->connect_error]), "\n";
    }
    $m = null;
    id();
}
"#
    .replace("$i < 9)", &format!("$i < {})", names.len()));
    let load = |name: &[u8]| {
        let request = packet(1, &[b"\xFB", name].concat());
        vec![greeting(), ok(2), request, ok(3)]
    };
    let mut cases: Vec<_> = names.iter().map(|n| load(n)).collect();
    cases.extend((0..11).map(|_| load(b"/nonexistent/file")));
    let at = greeting()
        .windows(21)
        .position(|w| w == b"mysql_native_password")
        .expect("the method");
    let hello = packet(
        0,
        &[&greeting()[4..at], b"caching_sha2_password\0"].concat(),
    );
    cases.extend((0..6).map(|_| vec![hello.clone(), packet(2, &[1, 4])]));
    check("streams_that_a_connection_opens", &client, cases);
}

/// The variables of a statement have no names; and what a handler throws for
/// a socket path that is too long waits for the connection.
#[test]
fn named_variables_and_a_long_socket_path() {
    let client = r#"<?php
function attempt($f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' after ', $e->getPrevious()?->getMessage(), "\n";
    }
}
mysqli_report(MYSQLI_REPORT_OFF);
$m = mysqli_connect('127.0.0.1', 'user', 'secret', '', {PORT});
$s = $m->prepare('SELECT');
$t = 's';
attempt(fn () => $s->bind_param(types: 's', vars: $v));
attempt(fn () => $s->bind_param('s', x: $v));
attempt(fn () => $s->bind_param(...['types' => 's', 'x' => 1]));
attempt(fn () => mysqli_stmt_bind_param($s, 's', x: $v));
attempt(fn () => $s->bind_result(vars: $v));
attempt(fn () => mysqli_stmt_bind_result($s, x: $v));
attempt(fn () => $s->bind_param('s', $t));
set_error_handler(function ($no, $text) {
    echo "$text\n";
    throw new Exception('handler');
});
foreach ([MYSQLI_REPORT_OFF, MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT] as $report) {
    mysqli_report($report);
    $m = mysqli_init();
    attempt(fn () => $m->real_connect('localhost', 'u', 'p', '', 0, str_repeat('/long', 60)));
    echo json_encode([$m->connect_errno, $m->connect_error]), "\n";
}
"#;
    let case = vec![greeting(), ok(2), prepared()];
    check("named_variables_and_a_long_socket_path", client, vec![case]);
}
