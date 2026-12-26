<?php
// Conversions and the order of argument checks: http_build_query() with
// closures and odd encoding types, setcookie() options, proc_open(),
// error_log()'s type, the extension name of ini_get_all(), assert() texts.
class S { function __toString() { return "C"; } }
class O {}
set_error_handler(function ($n, $m) {
    echo "[$n] $m\n";
    return true;
});
function t($f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', addcslashes($e->getMessage(), "\0"), "\n";
    }
}
t(fn() => http_build_query(['cb' => fn() => 1, 'x' => 1]));
t(fn() => http_build_query(['a' => ['b' => strlen(...)], 'g' => (fn() => yield 1)()]));
t(fn() => http_build_query(fn() => 1));
foreach (['3x', 1.5, '2.5', 2.0, 'abc', NAN, true, null] as $enc) {
    t(fn() => http_build_query(['a b' => 'c d'], '', '&', $enc));
}
t(fn() => setcookie('a', 'b', ['path' => [], 'domain' => new O]));
t(fn() => setcookie('a', 'b', ['expires' => new O, 'samesite' => []]));
t(fn() => proc_open([], [], $p, "/tmp\0"));
t(fn() => proc_open([''], [], $p, "/tmp\0"));
t(fn() => proc_open(["a\0"], 5, $p));
t(fn() => proc_open([], [], $p));
// Cut to a C int: types 3 and 2.
t(fn() => error_log('x', 4294967299, '/dev/null'));
t(fn() => error_log('x', -4294967294));
foreach (['core', 'Core', 'date', 'Date', 'SPL', 'spl', ''] as $ext) {
    t(fn() => is_array(ini_get_all($ext)));
}
t(fn() => assert(false, "a\0b"));
ini_set('assert.exception', '0');
t(fn() => assert(false, "a\0b"));
t(fn() => assert(false, "\0b"));
$k = array_flip(array_keys(ini_get_all('core')));
var_dump($k['sendmail_path'] < $k['SMTP'], $k['SMTP'] < $k['smtp_port']);
t(fn() => [disk_free_space(''), diskfreespace(''), disk_total_space('')]);
var_dump(isset(ini_get_all('core')['date.timezone']), isset(ini_get_all('date')['precision']));
