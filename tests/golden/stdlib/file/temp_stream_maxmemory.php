<?php
// php://temp moves to a file once a write reaches maxmemory (2 MiB): fstat()
// then shows an inode, a stream opened "r" can be written from there on, and
// an append stream writes at its position.
foreach (['w+', 'r', 'a+'] as $mode) {
    foreach (['php://temp/maxmemory:4', 'php://temp/MaxMemory:0', 'php://temp', 'php://memory'] as $uri) {
        echo "$uri $mode\n";
        $f = fopen($uri, $mode);
        foreach (['abc', 'defg'] as $data) {
            var_dump(@fwrite($f, $data), fstat($f)['ino'] > 0, ftell($f), feof($f));
        }
        var_dump(rewind($f), fread($f, 3), @fwrite($f, 'XY'), stream_get_contents($f), feof($f), ftell($f));
        var_dump(fseek($f, -2, SEEK_END), fgets($f), @ftruncate($f, 5), fstat($f)['size']);
        var_dump(stream_get_meta_data($f)['mode'], stream_get_contents($f, -1, 0));
    }
}
$f = fopen('php://temp', 'w+');
var_dump(fwrite($f, str_repeat('x', 2097151)), fstat($f)['ino'] > 0);
var_dump(fwrite($f, 'y'), fstat($f)['ino'] > 0, strlen(stream_get_contents($f, -1, 0)), $f);
