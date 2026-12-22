<?php
// The stream's own state behind filters: seeks flush, a fatal read filter
// sets eof, buffered bytes count as unread, and only a user filter keeps the
// stream from being closed.
class W
{
    public $context;
    private $d = 'abcdef';
    private $p = 0;
    function stream_open($p, $m, $o, &$op) { return true; }
    function stream_read($n) { echo "{read}"; $r = substr($this->d, $this->p, $n); $this->p += strlen($r); return $r; }
    function stream_write($s) { echo "{write $s}"; return strlen($s); }
    function stream_eof() { echo "{eof}"; return $this->p >= strlen($this->d); }
    function stream_flush() { echo "{flush}"; return true; }
    function stream_seek($o, $w) { echo "{seek $o}"; $this->p = $o; return true; }
    function stream_tell() { return $this->p; }
    function stream_close() { echo "{close}\n"; }
}
stream_wrapper_register('ww', 'W');
class Bad extends php_user_filter
{
    function filter($in, $out, &$consumed, bool $closing): int
    {
        while (stream_bucket_make_writeable($in));
        return PSFS_ERR_FATAL;
    }
}
stream_filter_register('bad', 'Bad');
class Closer extends php_user_filter
{
    function filter($in, $out, &$consumed, bool $closing): int
    {
        if (!$closing) var_dump(fclose($this->stream));
        while ($b = stream_bucket_make_writeable($in)) { $consumed += $b->datalen; stream_bucket_append($out, $b); }
        return PSFS_PASS_ON;
    }
}
stream_filter_register('closer', 'Closer');
$h = null;
set_error_handler(function ($n, $m) use (&$h) {
    echo "[$m]\n";
    if (str_contains($m, 'data error')) var_dump(fclose($h));
    return true;
});

echo "-- seek on a filtered user stream\n";
$h = fopen('ww://x', 'r+');
stream_filter_append($h, 'string.toupper', STREAM_FILTER_WRITE);
fwrite($h, 'xy');
var_dump(rewind($h), fseek($h, 2));
fclose($h);

echo "-- fatal read filter\n";
foreach (['ww://x', 'php://memory'] as $u) {
    $h = fopen($u, 'r+');
    if ($u[0] === 'p') { fwrite($h, 'abc'); rewind($h); }
    stream_filter_append($h, 'bad', STREAM_FILTER_READ);
    var_dump(fread($h, 3));
    var_dump(stream_get_meta_data($h)['eof'], feof($h));
    fclose($h);
}

echo "-- unread bytes\n";
$h = fopen('php://memory', 'w+');
fwrite($h, 'hello world');
rewind($h);
stream_filter_append($h, 'string.rot13', STREAM_FILTER_READ);
var_dump(fread($h, 4), stream_get_meta_data($h)['unread_bytes']);
fclose($h);

echo "-- closing from inside\n";
$h = fopen('php://memory', 'w+');
$f = stream_filter_append($h, 'closer', STREAM_FILTER_WRITE);
var_dump(fwrite($h, 'a'), fclose($h));
$h = fopen('php://memory', 'w+');
fwrite($h, "\xff\xff\xff junk");
rewind($h);
$f = stream_filter_append($h, 'zlib.inflate', STREAM_FILTER_READ);
var_dump(fread($h, 5), is_resource($h), is_resource($f));

echo "-- pclose() on a directory\n";
var_dump(pclose(opendir('.')));
