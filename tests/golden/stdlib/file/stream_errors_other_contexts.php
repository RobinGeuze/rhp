<?php
// Stream errors raised outside a stream function's own operation: they are
// reported on the context of the stream worked on.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out)); // no checkout path in the output
class W {
    public $context;
    function stream_open($path, $mode, $options, &$opened) { return true; }
    function stream_write($data) { return strlen($data) + 1; }
    function stream_read($n) { return str_repeat('a', $n + 1); }
    function stream_eof() { return true; }
    function stream_stat() { return []; }
    function stream_flush() { return true; }
    function dir_opendir($path, $options) { return true; }
}
stream_wrapper_register('ww', 'W');
function last(string $what) {
    echo "$what:";
    foreach (stream_last_errors() as $e) {
        echo ' ', $e->code->name, ' (', $e->wrapperName, ', ', $e->severity, ')';
    }
    echo "\n";
    stream_clear_errors();
}
$silent = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Silent]]);
$throw = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Exception]]);

$o = new SplFileObject(__FILE__, 'r', false, $silent);
$o->fwrite('x');
last('SplFileObject::fwrite');
$o = new SplFileObject('php://memory', 'r+', false, $throw);
unset($o);

function filtered($ctx) {
    $f = fopen('ww://a', 'w', false, $ctx);
    stream_filter_append($f, 'convert.base64-encode');
    fwrite($f, 'abcd');
    last('fwrite');
    return $f;
}
$f = filtered($silent);
unset($f);
last('unset');
$f = filtered($silent);
$f = 1;
last('assignment');
$f = filtered($silent);
$a = [$f];
$f = null;
array_pop($a);
last('array_pop');
$f = fopen('ww://a', 'w', false, $silent);
$filter = stream_filter_append($f, 'convert.base64-encode');
fwrite($f, 'abcd');
last('fwrite');
stream_filter_remove($filter);
last('stream_filter_remove');
// a method named as a stream function is none
class M {
    public $f;
    function fread() { $this->f = null; }
}
$m = new M;
$m->f = filtered(null);
$m->fread();
echo "after\n";

$d = opendir('ww://a', $silent);
readdir($d);
last('readdir');

$f = fopen('ww://a', 'r+', false, $throw);
try {
    proc_open('true', [$f], $pipes);
} catch (StreamException $e) {
    do {
        echo $e->getCode(), ' ', $e->getMessage(), "\n";
    } while ($e = $e->getPrevious());
}

file(__DIR__, 0, $silent);
last('file');
readfile(__DIR__, false, $silent);
last('readfile');
@stream_socket_client('unix:///' . str_repeat('x', 200), $no, $str, 1, STREAM_CLIENT_CONNECT, $silent);
last('stream_socket_client');
stream_socket_enable_crypto(fopen('php://memory', 'r', false, $silent), true, STREAM_CRYPTO_METHOD_TLS_CLIENT);
last('stream_socket_enable_crypto');

ini_set('error_include_args', 1);
try {
    new finfo(FILEINFO_NONE, '/nope');
} catch (Exception $e) {
    echo $e->getMessage(), "\n";
}
ini_set('error_include_args', 0);

// closed at the end of the request: silent too
$left = filtered($silent);
$left2 = filtered(null);
echo "end\n";
