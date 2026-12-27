<?php
// Arguments are parsed in order: one that comes before a refused class is
// still coerced (with its deprecation), one after it is not looked at.
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
function t($f) {
    try { $r = $f(); echo is_scalar($r) || $r === null ? var_export($r, true) : get_debug_type($r), "\n"; }
    catch (Throwable $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }
}
$o = new stdClass;
// a scalar after a class-typed parameter
$s = socket_create(AF_UNIX, SOCK_STREAM, 0);
t(fn() => socket_set_option($s, SOL_SOCKET, SO_KEEPALIVE, 1.5));
t(fn() => socket_listen($o, 1.5));
t(fn() => socket_listen($s, []));
$im = imagecreatetruecolor(4, 4);
t(fn() => imagecolorallocate($im, 1.5, null, 3));
t(fn() => imagecolorallocate($o, 1.5, 2, 3));
t(fn() => imagearc($im, 1.5, 1, 1, 1, 0, 'x', 0));
t(fn() => collator_compare(new Collator('en'), null, []));
t(fn() => curl_setopt($o, 1.5, 1));
t(fn() => curl_setopt(curl_init(), 1.5, 1));
t(fn() => curl_setopt(curl_init(), 'x', 1));
// a class or a scalar
t(fn() => imagestring($im, null, 0, 0, 'a', 1));
t(fn() => imagestring($im, $o, 0, 0, 'a', 1));
t(fn() => imagestring($im, 1.5, 0, 0, 'a', 1));
// null where the stub allows it and zpp does not
t(fn() => mb_encode_mimeheader('a', null));
t(fn() => stream_wrapper_register('x', 'NoSuchClass'));
t(fn() => stream_select($im, $im, $im, 0));
// the same through a callable, with unpacking and by name
$f = 'socket_listen';
t(fn() => $f($o, 1.5));
t(fn() => call_user_func_array($f, [$s, []]));
t(fn() => $f(...[$o, 1]));
t(fn() => socket_listen(backlog: [], socket: $o));
// deprecations of the function's own come first
$c = IntlCalendar::createInstance('UTC');
t(fn() => intlcal_set([], 1, 2));
t(fn() => $c->set(1, 2, []));
t(fn() => new ReflectionMethod([]));
// the exceptions' constructors
t(fn() => new Exception([]));
t(fn() => new Exception('a', 'b'));
t(fn() => new Exception(null, 1.5, null));
t(fn() => new ErrorException('a', 0, 1, [], 1));
t(fn() => new Error('a', 0, $o));
t(fn() => new RecursiveIteratorIterator($o));
t(fn() => new RecursiveTreeIterator(new ArrayIterator([])));
$d = new DOMDocument;
t(fn() => $d->contains($o));
t(fn() => $d->contains(1));
t(fn() => Closure::bind(fn() => 1, true));
t(fn() => (new ReflectionClass('Exception'))->initializeLazyObject(true));
