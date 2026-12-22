<?php
// proc_open() with user streams whose stream_cast gives nothing usable: every
// stream on the way warns, and a value that is no stream throws.
class W
{
    public $context;
    static $cast;
    function stream_open($p, $m, $o, &$op) { return true; }
    function stream_flush() { return true; }
    function stream_seek($o, $w) { return true; }
    function stream_tell() { return 0; }
    function stream_close() {}
    function stream_cast($as) { return (self::$cast)(); }
}
stream_wrapper_register('ww', 'W');
set_error_handler(function ($n, $m) { echo "[$m]\n"; return true; });
$fp = fopen('ww://x', 'r+');
$closed = fopen('php://memory', 'r');
fclose($closed);
foreach ([
    'false' => fn() => false,
    'itself' => fn() => $fp,
    'memory' => fn() => fopen('php://memory', 'r+'),
    'int' => fn() => 5,
    'closed' => fn() => $closed,
] as $name => $f) {
    echo "== $name\n";
    W::$cast = $f;
    try {
        var_dump(proc_open(['true'], [1 => $fp], $pipes));
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
    try {
        $r = [$fp];
        $w = $x = null;
        var_dump(stream_select($r, $w, $x, 0));
    } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
