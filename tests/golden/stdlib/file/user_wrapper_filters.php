<?php
// Filters on a stream of a user wrapper, and the chunk size they read with.
class W {
    public $context;
    public static string $data = '';
    private int $pos = 0;
    function stream_open($p, $m, $o, &$op) { if ($m[0] === 'w') self::$data = ''; return true; }
    function stream_read($n) { echo "read $n\n"; $r = substr(self::$data, $this->pos, $n); $this->pos += strlen($r); return $r; }
    function stream_write($d) { echo 'write ', $d, "\n"; self::$data .= $d; return strlen($d); }
    function stream_eof() { return $this->pos >= strlen(self::$data); }
    function stream_seek($o, $w) { echo "seek $o $w\n"; $this->pos = $o; return true; }
    function stream_tell() { return $this->pos; }
    function stream_flush() { echo "flush\n"; return true; }
    function stream_close() { echo "close\n"; }
    function stream_stat() { return []; }
}
stream_wrapper_register('user', 'W');
$f = fopen('user://a', 'w');
stream_filter_append($f, 'string.rot13', STREAM_FILTER_WRITE);
var_dump(fwrite($f, "Hello\nWorld\n"), ftell($f), fflush($f));
fclose($f);
$f = fopen('user://a', 'r');
stream_filter_append($f, 'string.rot13', STREAM_FILTER_READ);
var_dump(fgets($f), ftell($f), feof($f), fread($f, 3), stream_get_contents($f), feof($f));
var_dump(rewind($f), fgets($f));
fclose($f);
$f = fopen('user://a', 'r');
stream_set_chunk_size($f, 4);
var_dump(fgets($f));
$h = stream_filter_append($f, 'string.toupper', STREAM_FILTER_READ);
var_dump(fgets($f), stream_filter_remove($h), feof($f));
fclose($f);
// a write filter that holds data back until the close
$f = fopen('user://a', 'w');
stream_filter_append($f, 'convert.base64-encode', STREAM_FILTER_WRITE);
fwrite($f, 'abcd');
fclose($f);
var_dump(W::$data);
