<?php
// convert.iconv.*: the bytes of an incomplete character it keeps between calls.
set_error_handler(function ($n, $m) { echo "E$n: $m\n"; return true; });
$f = sys_get_temp_dir() . '/rhp_iconv_split_' . getmypid();
foreach ([["abc\xe2\x82", null, "\xacdef"], ["abc\xe2", "\x82\xacdef"], ["a", "\xe2", "\x82", "\xac", "b"], ["a\xe2", "\x82", "", "\xac"], ["a\xe2\x82"], ["a\xf0\x9f", "\x98\x80b"], ["a\xe2\x82", "x", "y"]] as $parts) {
    echo '-- ', implode(' ', array_map(fn ($p) => $p === null ? 'flush' : bin2hex($p), $parts)), "\n";
    $h = fopen($f, 'w');
    stream_filter_append($h, 'convert.iconv.utf-8/utf-16le', STREAM_FILTER_WRITE);
    foreach ($parts as $p) var_dump($p === null ? fflush($h) : fwrite($h, $p));
    var_dump(fclose($h));
    echo bin2hex(file_get_contents($f)), "\n";
    file_put_contents($f, implode('', $parts));
    $h = fopen($f, 'r'); stream_set_chunk_size($h, 2);
    stream_filter_append($h, 'convert.iconv.utf-8/utf-16le', STREAM_FILTER_READ);
    var_dump(bin2hex(stream_get_contents($h)));
    fclose($h);
}
unlink($f);
