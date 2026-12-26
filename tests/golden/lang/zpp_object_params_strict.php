<?php
declare(strict_types=1);
// The same parameters in strict mode.
function t($f) {
    try { $r = $f(); echo is_scalar($r) || $r === null ? var_export($r, true) : get_debug_type($r), "\n"; }
    catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
}
$o = new stdClass;
$s = socket_create(AF_UNIX, SOCK_STREAM, 0);
$im = imagecreatetruecolor(4, 4);
t(fn() => socket_listen($o, 1.5));
t(fn() => socket_listen($s, 1.5));
t(fn() => imagecolorallocate($im, 1, 2, '3'));
t(fn() => imagestring($im, null, 0, 0, 'a', 1));
t(fn() => imagestring($im, '5', 0, 0, 'a', 1));
t(fn() => curl_setopt(curl_init(), '5', 1));
t(fn() => new Exception(1));
t(fn() => new Exception('a', null));
t(fn() => Closure::bind(fn() => 1, null, 1));
t(fn() => Closure::bind(true, null));
t(fn() => (new DOMXPath(new DOMDocument))->registerPhpFunctions(1));
t(fn() => (new SplTempFileObject)->fwrite('a', '1'));
