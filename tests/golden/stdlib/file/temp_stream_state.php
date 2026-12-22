<?php
// fstat() of a read-only memory/temp stream, and the unread bytes of a
// php://temp stream that moved to a file (its own stream is unbuffered).
foreach (['php://memory', 'php://temp'] as $u) {
    foreach (['r', 'r+', 'a'] as $m) {
        printf("%s %s %o\n", $u, $m, fstat(fopen($u, $m))['mode']);
    }
}
$h = fopen('php://temp/maxmemory:4', 'w+');
fwrite($h, 'hello world');
rewind($h);
var_dump(fread($h, 5), stream_get_meta_data($h)['unread_bytes'], ftell($h));
