<?php
// error_include_args: the running function's arguments in its warnings.
// (The buffer keeps the checkout path out; it is not removable, so ob_end_clean()
// below fails.)
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out), 0, 0);
set_include_path('.');

function inc(...$a) {
    include_once $a[0];
}
class C {
    static function m($x) {
        return hex2bin($x);
    }
}
function calls() {
    inc('nope<b>', 1);
    C::m('abc');
    hex2bin(string: "a\0<b>\"&");
    fopen('/nope', mode: 'r');
    file_get_contents('data:nope', false, null);
    array_map('fopen', ['/nope1'], ['r']);
    $f = 'unlink';
    $f('/nope)');
    @opendir('/nope');
    echo error_get_last()['message'], "\n";
    password_hash('secret', PASSWORD_BCRYPT, ['salt' => 'x', 'cost' => 4]);
    unserialize('a:1:{', ['allowed_classes' => false]);
    ob_end_clean();
    $r = fopen('php://memory', 'r');
    fwrite($r, str_repeat('long', 10));
    // not php_error_docref's: no arguments
    strlen(null);
    trigger_error('foo(): bar');
    try {
        fopen('', 'r');
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
calls();
var_dump(ini_set('error_include_args', '1'));
calls();
ini_set('html_errors', '1');
calls();
ini_set('docref_root', '/manual/');
ini_set('docref_ext', '.html');
inc('nope<b>', 1);
hex2bin('abc');
ini_set('html_errors', '0');
set_error_handler(function ($n, $m) {
    echo "handler: $m\n";
});
calls();
ini_restore('error_include_args');
calls();
