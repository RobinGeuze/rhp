<?php
$p = proc_open([PHP_BINARY, '-n', __DIR__ . '/child.inc'], [['socket'], ['socket'], ['pipe', 'w']], $pipes);
fwrite($pipes[0], "line\n0123456789abcdef");
stream_socket_shutdown($pipes[0], STREAM_SHUT_WR);
echo stream_get_contents($pipes[2]);
echo stream_get_contents($pipes[1]), "\n";
var_dump(proc_close($p));
