<?php
// A FIFO opened by name: no position, stream_set_blocking() works, a write
// that would block says how far it came.
set_error_handler(fn($n, $m) => print "  $m\n");
$n = sys_get_temp_dir() . '/rhp_unseekable_' . getmypid();
posix_mkfifo($n, 0600);
$r = fopen($n, 'r+');
var_dump(stream_get_meta_data($r)['seekable'], ftell($r));
fwrite($r, "abc\ndef\n");
var_dump(ftell($r), fgets($r), ftell($r), fseek($r, 0), rewind($r), ftell($r));
var_dump(stream_set_blocking($r, false), fread($r, 100), fread($r, 10), feof($r));
$w = fopen($n, 'w');
var_dump(stream_set_blocking($w, false), stream_get_meta_data($w)['blocked']);
$sent = @fwrite($w, str_repeat('x', 4000000));
var_dump(is_int($sent) && $sent > 0 && $sent < 4000000);
$got = 0;
while (($s = fread($r, 8192)) !== false && $s !== '') {
    $got += strlen($s);
}
var_dump($got === $sent);
var_dump(file_put_contents('php://filter/write=string.toupper/resource=' . $n, 'filtered'));
var_dump(fread($r, 100));
fclose($w);
fclose($r);
unlink($n);
try {
    fopen('php://filter/resource=', 'r');
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
