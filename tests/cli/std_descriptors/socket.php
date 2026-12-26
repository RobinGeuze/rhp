<?php
// A standard stream on a socket is a socket stream.
$code = '$m = stream_get_meta_data(STDIN); echo $m["stream_type"], " ", $m["mode"], " ", var_export($m["seekable"], true), "\n", fgets(STDIN);';
$p = proc_open([PHP_BINARY, '-n', '-r', $code], [['socket'], ['pipe', 'w']], $pipes);
fwrite($pipes[0], "a line\n");
echo stream_get_contents($pipes[1]);
proc_close($p);
