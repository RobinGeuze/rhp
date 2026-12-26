<?php
// A client opened without STREAM_CLIENT_CONNECT has no socket: what the
// stream functions make of it.
set_error_handler(function ($n, $m) { echo '[', preg_replace('/errno=\d+ .*/', 'errno', $m), "]\n"; });
$ops = [
    'feof' => fn($s) => feof($s),
    'fread' => fn($s) => fread($s, 10),
    'fgets' => fn($s) => fgets($s),
    'stream_get_contents' => fn($s) => stream_get_contents($s),
    'stream_copy_to_stream' => fn($s) => stream_copy_to_stream($s, fopen('php://memory', 'w')),
    'stream_socket_recvfrom' => fn($s) => stream_socket_recvfrom($s, 10),
    'stream_socket_get_name' => fn($s) => stream_socket_get_name($s, false),
    'stream_set_blocking' => fn($s) => stream_set_blocking($s, false),
    'stream_socket_shutdown' => fn($s) => stream_socket_shutdown($s, STREAM_SHUT_RDWR),
    'stream_socket_enable_crypto' => fn($s) => stream_socket_enable_crypto($s, true, STREAM_CRYPTO_METHOD_TLS_CLIENT),
    'stream_select' => function ($s) {
        $r = [$s];
        $w = $e = null;
        try { return [stream_select($r, $w, $e, 0), count($r)]; } catch (Error $e) { return get_class($e) . ': ' . $e->getMessage(); }
    },
    'timed_out' => fn($s) => stream_get_meta_data($s)['timed_out'],
];
foreach (['tcp', 'udp', 'tls'] as $p) {
    foreach ($ops as $n => $f) {
        $s = stream_socket_client("$p://127.0.0.1:1", $e, $m, 1, 0);
        stream_set_timeout($s, 1);
        echo "$p $n: ", json_encode($f($s)), "\n";
        fclose($s);
    }
}
