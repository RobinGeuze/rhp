<?php
// A port that does not fit in 16 bits is refused instead of wrapping.
foreach (['127.0.0.1:65536', '127.0.0.1:131153', '127.0.0.1:-1', '[::1]:65537'] as $a) {
    foreach (['tcp', 'udp'] as $t) {
        var_dump(@stream_socket_client("$t://$a", $no, $err, 1), $no, $err);
        echo error_get_last()['message'], "\n";
        error_clear_last();
        var_dump(@stream_socket_server("$t://$a", $no, $err, STREAM_SERVER_BIND), $no, $err);
        echo error_get_last()['message'], "\n";
        error_clear_last();
    }
}
$u = stream_socket_server('udp://127.0.0.1:0', $no, $err, STREAM_SERVER_BIND);
var_dump(@stream_socket_sendto($u, 'x', 0, '127.0.0.1:65617'));
echo error_get_last()['message'] ?? 'none', "\n";
