<?php
// php://temp moves to a file at maxmemory; the stream looks the same.
foreach (['php://temp/maxmemory:4', 'php://temp/maxmemory:0', 'php://temp', 'php://memory'] as $u) {
    $f = fopen($u, 'w+');
    foreach (['abc', 'defg', 'h'] as $s) { var_dump(fwrite($f, $s)); }
    fseek($f, 1); fwrite($f, 'X'); var_dump(ftell($f), stream_get_contents($f), feof($f));
    rewind($f); var_dump(fread($f, 3), fstat($f)['size'], ftruncate($f, 2), stream_get_contents($f, -1, 0));
    $m = stream_get_meta_data($f); var_dump($m['stream_type'], $m['mode'], $m['uri'], $m['seekable']);
    fclose($f);
}
