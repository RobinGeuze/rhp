//! shmop, sysvshm, sysvsem and sysvmsg against php. They use ids of the
//! system, which belong to nobody's process and may be used up: every script
//! has a key of its own, removes what it made, and says so when it got no id;
//! then there is nothing to compare. (What needs no id is a golden,
//! `tests/golden/ext/sysv`.)

use rhp_difftest::{php_available, run_php, run_rhp};

// memory_limit counts what the engine allocates.
#[global_allocator]
static ALLOC: rhp_values::mem::CountingAlloc = rhp_values::mem::CountingAlloc;

/// KEY in a script is a key nobody else uses.
fn check(name: &str, n: u32, script: &str) {
    if !php_available() {
        eprintln!("skipping {name}: no php");
        return;
    }
    let key = 0x7200_0000 + (std::process::id() % 0x10_0000) * 16 + n;
    let script = script.replace("KEY", &key.to_string()).replacen(
        "<?php",
        "<?php set_error_handler(fn($n, $m) => print(\"[$n] $m\\n\"));",
        1,
    );
    let php = run_php(script.as_bytes()).unwrap();
    if String::from_utf8_lossy(&php).contains("NO ID") {
        eprintln!("skipping {name}: the system has no id left");
        return;
    }
    let rhp = run_rhp(script.as_bytes()).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&rhp),
        String::from_utf8_lossy(&php),
        "{name}: rhp (left) and php (right)"
    );
}

#[test]
fn shared_memory_block() {
    check(
        "shmop",
        0,
        r#"<?php
$s = @shmop_open(KEY, 'n', 0600, 64) ?: exit('NO ID');
function tr($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
try {
    var_dump(shmop_size($s), shmop_write($s, "hel\0lo", 3), shmop_read($s, 0, 10));
    foreach ([[-1, 1], [65, 1], [64, 0], [60, 5], [0, -1], [PHP_INT_MAX, PHP_INT_MAX], [1, PHP_INT_MAX]] as [$at, $n]) {
        tr(fn() => shmop_read($s, $at, $n));
    }
    foreach ([-1, 64, 65, PHP_INT_MAX] as $at) {
        tr(fn() => shmop_write($s, 'x', $at));
    }
    var_dump(shmop_write($s, str_repeat('y', 100), 60), shmop_read($s, 58, 6));
    $r = shmop_open(KEY, 'a', 0, 0);
    tr(fn() => shmop_write($r, 'x', 0));
    tr(fn() => clone $r);
    tr(fn() => serialize($r));
    var_dump($r, @shmop_open(KEY, 'n', 0600, 64), @shmop_open(KEY, 'c', 0600, 6400));
} finally {
    var_dump(shmop_delete($s));
}
var_dump(shmop_read($s, 0, 3), @shmop_open(KEY, 'a', 0, 0));
"#,
    );
}

#[test]
fn shared_variables() {
    check(
        "sysvshm",
        1,
        r#"<?php
$h = @shm_attach(KEY, 2000) ?: exit('NO ID');
function tr($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
class Sleeps { public $a = 1; function __sleep() { throw new Exception('asleep'); } }
class Names { function __sleep() { return ['nope']; } }
class Wakes { public $x = 1; function __serialize(): array { return [1]; } function __unserialize(array $d): void { throw new Exception('awake'); } }
try {
    foreach ([1, 1.5, "a\0b", [1, 2, ['a' => null]], new ArrayObject([1]), true, null] as $i => $v) {
        var_dump(shm_put_var($h, $i, $v), shm_get_var($h, $i));
    }
    tr(fn() => shm_put_var($h, 9, str_repeat('x', 3000)));
    tr(fn() => shm_put_var($h, 9, new Sleeps));
    var_dump(shm_put_var($h, 10, new Names), shm_get_var($h, 10), shm_put_var($h, 11, new Wakes));
    tr(fn() => shm_get_var($h, 11));
    var_dump(shm_remove_var($h, 10), shm_remove_var($h, 11));
    tr(fn() => shm_get_var($h, 99));
    var_dump(shm_has_var($h, 9), shm_remove_var($h, 2));
    tr(fn() => shm_remove_var($h, 2));
    var_dump(shm_has_var($h, 3), shm_put_var($h, 3, 'shorter'), shm_get_var($h, 3), shm_get_var($h, 6), shm_put_var($h, PHP_INT_MIN, 'k'), shm_get_var($h, PHP_INT_MIN));
    $again = shm_attach(KEY);
    var_dump(shm_get_var($again, 1), $again == $h);
} finally {
    var_dump(shm_remove($h));
}
shm_detach($h);
tr(fn() => shm_get_var($h, 0));
tr(fn() => shm_detach($h));
"#,
    );
}

/// Anybody with access can write to a segment: what is in one is not trusted.
#[test]
fn corrupted_shared_variables() {
    check(
        "corrupted sysvshm",
        2,
        r#"<?php
function segment(int $start, int $end, int $free, int $total, string $chunks): string {
    return "PHP_SM\0\0" . pack('q4', $start, $end, $free, $total) . $chunks;
}
function chunk(int $key, int $length, int $next, string $mem): string {
    return pack('q3', $key, $length, $next) . $mem;
}
foreach ([
    'zeros' => str_repeat("\0", 400),
    'good' => segment(40, 72, 440, 512, chunk(1, 8, 32, "i:42;\0\0\0")),
    'bad data' => segment(40, 72, 440, 512, chunk(1, 8, 32, 'O:99:"x"')),
    'data that ends early' => segment(40, 88, 424, 512, chunk(1, 16, 48, 'a:99999999:{i:0;')),
    'a chunk that is its own next' => segment(40, 72, 440, 512, chunk(3, 8, 0, "i:42;\0\0\0")),
] as $name => $bytes) {
    echo "== $name\n";
    $s = @shmop_open(KEY, 'n', 0600, 512) ?: exit('NO ID');
    try {
        shmop_write($s, $bytes, 0);
        $h = shm_attach(KEY);
        foreach ([1, 2, 0] as $k) {
            var_dump(shm_has_var($h, $k), @shm_get_var($h, $k));
        }
        var_dump(shm_put_var($h, 1, 'abc'), shm_get_var($h, 1), shm_put_var($h, 5, str_repeat('q', 100)), @shm_remove_var($h, 2));
        shm_detach($h);
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    } finally {
        shmop_delete($s);
        unset($s);
    }
}
"#,
    );
}

#[test]
fn message_queue() {
    check(
        "sysvmsg",
        3,
        r#"<?php
$q = @msg_get_queue(KEY, 0600) ?: exit('NO ID');
function tr($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
class Names { function __sleep() { return ['nope']; } }
class Wakes { public $x = 1; function __serialize(): array { return [1]; } function __unserialize(array $d): void { throw new Exception('awake'); } }
try {
    foreach ([[1, 's'], [2, [1, 2]], [3, 1.5], [4, INF], [5, -INF], [6, NAN], [7, true], [8, -7], [9, null]] as [$t, $v]) {
        foreach ([true, false] as $serialize) {
            tr(fn() => msg_send($q, $t, $v, $serialize, false));
            tr(function () use ($q, $serialize) {
                $ok = @msg_receive($q, 0, $type, 2000, $out, $serialize, MSG_IPC_NOWAIT, $error);
                return [$ok, $type, $out, $error === MSG_ENOMSG];
            });
        }
    }
    foreach ([0.0, -0.0] as $zero) { msg_send($q, 1, $zero, false); msg_receive($q, 0, $type, 100, $out, false); var_dump($out); }
    msg_send($q, 1, new Names);
    msg_receive($q, 0, $type, 100, $out);
    msg_send($q, 1, new Wakes);
    tr(function () use ($q, &$out) { return msg_receive($q, 0, $type, 100, $out); });
    var_dump($out);
    msg_send($q, 1, 'not serialized', false);
    tr(function () use ($q) { return [msg_receive($q, 0, $type, 100, $out, true, 0, $error), $out, $error]; });
    msg_send($q, 1, 'too long', false);
    tr(fn() => @msg_receive($q, 0, $type, 3, $out, false));
    tr(function () use ($q) { return [msg_receive($q, 0, $type, 3, $out, false, MSG_NOERROR), $out]; });
    tr(fn() => msg_receive($q, 0, $type, 0, $out));
    tr(fn() => @msg_send($q, 0, 'x', false, false));
    foreach ([3, 1, 2] as $t) { msg_send($q, $t, "m$t", false); }
    foreach ([2, -5, 0] as $want) { msg_receive($q, $want, $type, 10, $out, false); var_dump($type, $out); }
    var_dump(array_keys(msg_stat_queue($q)), msg_set_queue($q, ['msg_qbytes' => 1000]), msg_stat_queue($q)['msg_qbytes'], msg_queue_exists(KEY));
    tr(fn() => clone $q);
} finally {
    var_dump(msg_remove_queue($q));
}
var_dump(msg_queue_exists(KEY), @msg_stat_queue($q));
"#,
    );
}

#[test]
fn semaphore() {
    check(
        "sysvsem",
        4,
        r#"<?php
$s = @sem_get(KEY, 1, 0600) ?: exit('NO ID');
function tr($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
try {
    var_dump($s, sem_acquire($s), sem_release($s));
    $same = sem_get(KEY);
    var_dump(sem_acquire($s), sem_acquire($s, true), sem_acquire($same, true));
    unset($same);
    var_dump(sem_release($s));
    tr(fn() => clone $s);
    tr(fn() => serialize($s));
} finally {
    var_dump(sem_remove($s));
}
var_dump(@sem_remove($s));
"#,
    );
}
