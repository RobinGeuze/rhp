<?php
// proc_open() casts a user wrapper's stream to its descriptor.
set_error_handler(function ($n, $m) { echo "$n: $m\n"; return true; });
class W {
    public $context;
    public static $inner;
    function stream_open($p, $m, $o, &$op) { return true; }
    function stream_write($d) { echo "write\n"; return strlen($d); }
    function stream_flush() { echo "flush\n"; return true; }
    function stream_cast($as) { echo 'cast ', $as, "\n"; return self::$inner; }
    function stream_eof() { return true; }
    function stream_close() { echo "close\n"; }
}
stream_wrapper_register('user', 'W');
foreach ([tmpfile(), false] as $inner) {
    W::$inner = $inner;
    $f = fopen('user://x', 'w');
    fwrite($f, 'data');
    $p = proc_open('echo child', [1 => $f], $pipes);
    var_dump(is_resource($p));
    if ($p) proc_close($p);
    if ($inner) { rewind($inner); var_dump(stream_get_contents($inner)); }
    fclose($f);
}
