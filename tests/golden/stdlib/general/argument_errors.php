<?php
// Arguments php refuses with a ValueError: NUL bytes, flags and numbers out of
// range.
// The directory of the script is not part of the output.
function strip_dir($s) { return str_replace(__DIR__ . '/', '', $s); }
ob_start('strip_dir');
function t($f) {
    try {
        $r = $f();
        echo is_scalar($r) || $r === null ? var_export($r, true) : json_encode($r), "\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', str_replace("\0", '<NUL>', $e->getMessage()), "\n";
    }
}
foreach (["x", "Strict", "lax", "NONE", "", "a\0b", "Lax "] as $m) {
    t(fn() => setcookie("a", "b", ["samesite" => $m]));
    t(fn() => setrawcookie("a", "b", ["samesite" => $m, "partitioned" => true]));
}
t(fn() => setcookie("a", "b", ["x\0y" => 1]));
$one = [
    'getenv', 'putenv', 'dl', 'file_exists', 'is_file', 'is_dir', 'is_link', 'is_readable',
    'is_writable', 'is_writeable', 'is_executable', 'stat', 'lstat', 'filesize', 'fileperms',
    'fileinode', 'fileowner', 'filegroup', 'fileatime', 'filemtime', 'filectime', 'filetype',
    'linkinfo', 'readlink', 'set_include_path', 'touch',
];
foreach ($one as $f) {
    t(fn() => $f("a\0b"));
}
foreach (array_slice($one, 3, 19) as $f) {
    echo $f, ' ';
    t(fn() => $f(''));
}
t(fn() => chmod("a\0b", 0));
t(fn() => openlog("a\0b", 0, 8));
t(fn() => parse_str("a=1\0b", $x));
t(fn() => proc_open("true", [], $p, "a\0b"));
t(fn() => error_log("x", 3));
t(fn() => error_log("x", 3, null));
t(fn() => error_log("x", 3, ""));
t(fn() => error_log("x", 3, "a\0b"));
t(fn() => error_log("x", 1));
t(fn() => error_log("x", 2));
t(fn() => error_log("x", 3, "/nonexistent-rhp/y"));
t(fn() => ini_parse_quantity("1\0b"));
t(fn() => ini_get_all("a\0b"));
foreach (['chown', 'chgrp', 'lchown', 'lchgrp'] as $f) {
    t(fn() => $f('/nonexistent-rhp', 'nosuch rhp name'));
    t(fn() => $f('/nonexistent-rhp', "nosuch rhp\0name"));
}
foreach ([-1, 3, 99] as $m) {
    t(fn() => array_filter([], null, $m));
    t(fn() => array_change_key_case([], $m));
    t(fn() => scandir("/nonexistent-rhp", $m));
}
foreach ([-1, 0, 1, 2, 3, 4, 7, 8, 14, 15, 16] as $m) {
    t(fn() => pathinfo("/a/b.c", $m));
    t(fn() => pathinfo("", $m));
}
t(fn() => pathinfo("a", PATHINFO_EXTENSION));
t(fn() => str_replace("\0", '<NUL>', pathinfo("a\0b/c\0.d")));
foreach ([PHP_INT_MAX, PHP_INT_MIN, 2147483648, -2147483649, -2147483648, -20] as $m) {
    t(fn() => number_format(15, $m));
    t(fn() => number_format(1.5, $m));
}
foreach ([-1, 4294967296, PHP_INT_MAX] as $m) {
    t(fn() => sleep($m));
    t(fn() => usleep($m));
}
foreach (['%$s', '%*$s', '%.*$s', '%0$s', '%1$s', '%99999999999$s', '%$', '%-$s'] as $m) {
    t(fn() => sprintf($m, "a", "b"));
}
t(fn() => vsprintf('%$s', ["a"]));
t(fn() => explode("", "a"));
t(fn() => setlocale(LC_ALL, ["C"], "x"));
t(fn() => setlocale(LC_ALL, "C", ["x"]));
t(fn() => setlocale(LC_ALL, ["C"], ["x"], 1));
t(fn() => setlocale(LC_ALL, "a\0b"));
t(fn() => setlocale(LC_ALL, ["a\0b"]));
t(fn() => setlocale(LC_ALL, "C", "a\0b"));
t(fn() => setlocale(LC_ALL, new stdClass));
t(fn() => setlocale(LC_ALL, "C", new stdClass));
t(fn() => setlocale(LC_ALL, ["nonexistent", "C"]));
t(fn() => ftok(__FILE__, "a") === ftok(__FILE__, "a") && ftok(__FILE__, "a") !== ftok(__FILE__, "b"));
t(fn() => ftok("/nonexistent-rhp", "a"));
t(fn() => ftok("", "a"));
t(fn() => ftok("/", "ab"));
t(fn() => ftok("/", ""));
t(fn() => ftok("a\0", "a"));
foreach (["\f a\f", "\fa\f"] as $s) {
    t(fn() => bin2hex(trim($s)) . ' ' . bin2hex(ltrim($s)) . ' ' . bin2hex(chop($s)) . ' ' . bin2hex(trim($s, " ")));
}
foreach (["+0b11", "0b11", "-0b11", "0b", "0b-11", "-0b-11", "+0b 11", " \n0b11"] as $s) {
    t(fn() => intval($s, 0) . ' ' . intval($s, 2));
}
$mail = [
    ["a\0b" => 'v'], ["X-A" => "v\0w"], ["X-A" => ["x\0" => 'b']], ["X-A" => [1]], ["X\0A" => 1],
    ["From\0" => ['a']], ["X A" => ['b']], ["X-A" => "b\nc"], ["X:B" => "b"],
];
foreach ($mail as $h) {
    t(fn() => mail("a", "b", "c", $h));
}
t(fn() => request_parse_body(["a\0b" => 1]));
foreach (['7fffffffffffffff', '8000000000000000', 'ffffffffffffffffzz', 'zzffffffffffffffffff'] as $h) {
    t(fn() => hexdec($h));
    t(fn() => base_convert($h, 16, 10));
}
t(fn() => bindec(str_repeat('1', 70)));
t(fn() => octdec(str_repeat('7', 30) . '9'));
