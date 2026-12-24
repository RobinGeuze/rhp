//! Startup (`-d`) ini values run their directive's on_modify handler, as
//! php's module startup does: a sweep of memory_hard_limit_percent,
//! openssl.libctx and bcmath.scale values (the first two crossed with the
//! display settings), compared with `php -n` (stdout, stderr and exit
//! status) when the local php is rhp's release. The fixed cases are CLI
//! fixtures (`tests/cli/startup_ini`).

use std::io::{Read, Write};
use std::process::Command;
use std::time::Duration;

use rhp_difftest::php_bin;

const SCRIPT: &str = r#"echo "start\n";
var_dump(ini_get('memory_hard_limit_percent'));
var_dump(ini_get_all(null, false)['memory_hard_limit_percent']);
var_dump(error_get_last());
var_dump(ini_set('memory_hard_limit_percent', '200'));"#;

const BCMATH_SCRIPT: &str = r#"var_dump(bcscale(), ini_get('bcmath.scale'));
echo bcadd('1', '2'), "\n";
ini_set('bcmath.scale', '2');
var_dump(bcscale());
ini_restore('bcmath.scale');
var_dump(bcscale(), ini_get_all('bcmath')['bcmath.scale']['global_value']);"#;

const LIBCTX_SCRIPT: &str = r#"echo "start\n";
var_dump(ini_get('openssl.libctx'), error_get_last(), ini_set('openssl.libctx', 'default'));"#;

fn run(bin: &str, ini: &[&str]) -> (String, String, Option<i32>) {
    run_script(bin, ini, SCRIPT)
}

fn run_script(bin: &str, ini: &[&str], script: &str) -> (String, String, Option<i32>) {
    let mut c = Command::new(bin);
    c.arg("-n");
    for kv in ini {
        c.args(["-d", kv]);
    }
    let o = c.args(["-r", script]).output().expect("run engine");
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code(),
    )
}

const RHP: &str = env!("CARGO_BIN_EXE_rhp");

fn same_release() -> bool {
    let same = Command::new(php_bin())
        .args(["-n", "-r", "echo PHP_VERSION;"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout)
        == Command::new(RHP)
            .args(["-n", "-r", "echo PHP_VERSION;"])
            .output()
            .ok()
            .map(|o| o.stdout);
    if !same {
        eprintln!("skipping: php is missing or not rhp's release");
    }
    same
}

#[test]
fn openssl_libctx_matches_php() {
    if !same_release() {
        return;
    }
    let has_openssl = Command::new(php_bin())
        .args(["-n", "-r", "echo extension_loaded('openssl') ? 1 : 0;"])
        .output()
        .is_ok_and(|o| o.stdout == b"1");
    if !has_openssl {
        eprintln!("skipping: php -n has no openssl");
        return;
    }
    for v in ["bogus", "default", "custom", "", "Custom"] {
        let kv = format!("openssl.libctx={v}");
        for extra in [
            &[][..],
            &["display_errors=0"],
            &["display_errors=stderr"],
            &["display_startup_errors=0"],
            &["html_errors=1"],
            &["fatal_error_backtraces=0"],
            &["error_reporting=0"],
            &["error_reporting=0", "display_errors=0"],
        ] {
            let mut ini = vec![kv.as_str()];
            ini.extend_from_slice(extra);
            assert_eq!(
                run_script(&php_bin(), &ini, LIBCTX_SCRIPT),
                run_script(RHP, &ini, LIBCTX_SCRIPT),
                "-d {ini:?}"
            );
        }
    }
}

#[test]
fn startup_ini_matches_php() {
    if !same_release() {
        return;
    }
    for v in [
        "50",
        "abc",
        "150",
        "-1",
        "",
        "1e3",
        "0x",
        "99999999999999999999",
        "9223372036854775808",
    ] {
        let kv = format!("memory_hard_limit_percent={v}");
        for extra in [
            &[][..],
            &["display_errors=0"],
            &["display_errors=stderr"],
            &["display_startup_errors=0"],
            &["html_errors=1"],
        ] {
            let mut ini = vec![kv.as_str()];
            ini.extend_from_slice(extra);
            assert_eq!(run(&php_bin(), &ini), run(RHP, &ini), "-d {ini:?}");
        }
    }
}

#[test]
fn bcmath_scale_matches_php() {
    if !same_release() {
        return;
    }
    for v in ["4", "-1", "abc", "3x", " 7 ", "2147483648", "1k", ""] {
        let kv = format!("bcmath.scale={v}");
        assert_eq!(
            run_script(&php_bin(), &[&kv], BCMATH_SCRIPT),
            run_script(RHP, &[&kv], BCMATH_SCRIPT),
            "-d {kv}"
        );
    }
}

fn has_mysql() -> bool {
    let code = "echo (int) (extension_loaded('mysqli') && extension_loaded('pdo_mysql'));";
    let has = Command::new(php_bin())
        .args(["-n", "-r", code])
        .output()
        .is_ok_and(|o| o.stdout == b"1");
    if !has {
        eprintln!("skipping: no php with mysqli and pdo_mysql");
    }
    has && same_release()
}

/// ext/mysqlnd's and ext/mysqli's handlers: a quantity that is none warns, a
/// value that is refused leaves the default.
#[test]
fn mysql_settings_match_php() {
    let script = r#"foreach (['net_cmd_buffer_size', 'net_read_buffer_size', 'net_read_timeout', 'log_mask', 'mempool_default_size'] as $n) {
        var_dump(ini_get("mysqlnd.$n"), ini_set("mysqlnd.$n", '5000zz'), ini_get("mysqlnd.$n"));
    }
    foreach (['default_port', 'max_links', 'max_persistent'] as $n) {
        var_dump(ini_get("mysqli.$n"), ini_set("mysqli.$n", '5zz'));
    }"#;
    if !has_mysql() {
        return;
    }
    for ini in [
        &[
            "mysqlnd.net_cmd_buffer_size=1",
            "mysqlnd.net_read_buffer_size=x",
            "mysqlnd.net_read_timeout=x",
            "mysqli.default_port=70000",
            "mysqli.max_links=q",
        ][..],
        &[
            "mysqlnd.net_cmd_buffer_size=5000",
            "mysqlnd.log_mask=z",
            "mysqlnd.mempool_default_size=1K",
            "mysqli.default_port=-1",
            "mysqli.max_persistent=1q",
        ],
    ] {
        assert_eq!(
            run_script(&php_bin(), ini, script),
            run_script(RHP, ini, script),
            "-d {ini:?}"
        );
    }
}

/// Answers each connection with a greeting, then with one of `replies` for
/// each packet of the client; the last one takes `delay`.
fn mysql_server(replies: Vec<Vec<u8>>, delay: Duration) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("bound").port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            for (n, reply) in replies.iter().enumerate() {
                let mut header = [0; 4];
                if n + 1 == replies.len() {
                    std::thread::sleep(delay);
                }
                if s.write_all(reply).is_err() || s.read_exact(&mut header).is_err() {
                    break;
                }
                let len = u32::from_le_bytes([header[0], header[1], header[2], 0]);
                let mut body = vec![0; len as usize];
                if s.read_exact(&mut body).is_err() {
                    break;
                }
            }
        }
    });
    port
}

/// Packets, numbered from `first`.
fn mysql_packets(first: u8, payloads: &[&[u8]]) -> Vec<u8> {
    let packet = |(n, p): (usize, &&[u8])| {
        let len = (p.len() as u32).to_le_bytes();
        [&len[..3], &[first + n as u8], *p].concat()
    };
    payloads.iter().enumerate().flat_map(packet).collect()
}

const MYSQL_GREETING: &[u8] = b"\x0a8.4.13\0\x07\0\0\0abcdefgh\0\xDF\xF7\x2D\x02\0\x08\0\x15\0\0\0\0\0\0\0\0\0\0ijklmnopqrst\0mysql_native_password\0";
const MYSQL_OK: &[u8] = b"\0\0\0\x02\0\0\0";

/// A reply that comes after max_execution_time: where the timer counts the
/// wait, php stops at the query.
#[test]
fn a_query_over_the_time_limit_matches_php() {
    if !has_mysql() {
        return;
    }
    for connect in [
        "new mysqli('127.0.0.1', 'user', 'secret', '', PORT)",
        "new PDO('mysql:host=127.0.0.1;port=PORT', 'user', 'secret')",
    ] {
        let replies = vec![
            mysql_packets(0, &[MYSQL_GREETING]),
            mysql_packets(2, &[MYSQL_OK]),
            mysql_packets(1, &[MYSQL_OK]),
        ];
        let port = mysql_server(replies, Duration::from_millis(1500));
        let connect = connect.replace("PORT", &port.to_string());
        let script =
            format!("$db = {connect}; set_time_limit(1); $db->query('SELECT'); echo 'after';");
        let php = run_script(&php_bin(), &[], &script);
        assert_eq!(php, run_script(RHP, &[], &script), "{connect}");
    }
}

/// `mysqlnd.collect_memory_statistics`: php counts the calls of mysqlnd's
/// allocator and their bytes, rhp what they would be.
#[test]
fn mysqlnd_memory_statistics_match_php() {
    let switch = b"\xFEmysql_native_password\0ABCDEFGHIJKLMNOPQRST\0";
    let column = b"\x03def\0\0\0\x01a\0\x0c\x3F\0\x0b\0\0\0\x03\x01\0\0\0\0";
    let eof = b"\xFE\0\0\x02\0";
    let packets = mysql_packets;
    let replies = vec![
        packets(0, &[MYSQL_GREETING]),
        packets(2, &[switch]),
        packets(4, &[MYSQL_OK]),
        packets(1, &[b"\0\x01\0\x02\0\0\0\x04info"]),
        packets(1, &[b"\xFF\x28\x04#42000wrong"]),
        packets(
            1,
            &[b"\x01", column, eof, b"\x011", b"\x012", b"\x013", eof],
        ),
        packets(1, &[b"\x01", column, eof, b"\x011", eof]),
        packets(
            1,
            &[
                b"\0\x07\0\0\0\x01\0\x02\0\0\0\0",
                column,
                column,
                eof,
                column,
                eof,
            ],
        ),
        packets(1, &[b"\x01", column, eof, b"\0\0\x01\0\0\0", eof]),
        packets(1, &[b"\x01", column, eof, b"\0\0\x01\0\0\0", eof]),
        Vec::new(),
    ];
    let port = mysql_server(replies, Duration::ZERO);
    let script = r#"mysqli_report(MYSQLI_REPORT_OFF);
    function counted($what) {
        static $last = [];
        $now = array_filter(mysqli_get_client_stats(), fn ($k) => str_starts_with($k, 'mem_'), ARRAY_FILTER_USE_KEY);
        echo "$what:";
        foreach ($now as $k => $n) {
            if ($n != ($last[$k] ?? 0)) {
                echo " $k +", $n - ($last[$k] ?? 0);
            }
        }
        echo "\n";
        $last = $now;
    }
    $m = mysqli_init();
    $m->options(MYSQLI_INIT_COMMAND, 'unused');
    $m->close();
    counted('init');
    $m = mysqli_init();
    $m->options(MYSQLI_SET_CHARSET_NAME, 'latin1');
    $m->options(MYSQLI_OPT_NET_CMD_BUFFER_SIZE, 8192);
    $m->ssl_set('key', null, null, null, null);
    $m->ssl_set(null, null, null, null, null);
    counted('options');
    var_dump($m->real_connect('127.0.0.1', 'user', 'secret', '', {PORT}));
    counted('connect');
    $m->query('UPDATE');
    counted($m->info);
    $m->query('wrong');
    counted($m->error);
    $r = $m->query('SELECT' . str_repeat(' ', 9000));
    counted('stored');
    $r->free();
    counted('freed');
    $r = $m->query('SELECT', MYSQLI_USE_RESULT);
    while ($r->fetch_row());
    counted('used');
    $s = $m->prepare('SELECT ?, ?');
    counted('prepared');
    $a = 1;
    $b = '2';
    $s->bind_param('is', $b, $a);
    $s->bind_result($c);
    counted('bound');
    $s->execute();
    $s->fetch();
    counted("fetched $c");
    $s->execute(['a', str_repeat('b', 5000)]);
    $r = $s->get_result();
    counted('executed');
    $r->free();
    $s->close();
    counted('closed');
    $m->close();
    counted('gone');"#
        .replace("{PORT}", &port.to_string());
    if !has_mysql() {
        return;
    }
    for (ini, end) in [
        (
            "mysqlnd.collect_memory_statistics=1",
            "\ngone: mem_free_count +",
        ),
        ("mysqlnd.collect_memory_statistics=0", "\ngone:\n"),
    ] {
        let php = run_script(&php_bin(), &[ini], &script);
        assert!(php.0.contains(end), "-d {ini}: {php:?}");
        assert_eq!(php, run_script(RHP, &[ini], &script), "-d {ini}");
    }
}
