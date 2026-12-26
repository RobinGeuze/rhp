<?php
// Without STREAM_CLIENT_CONNECT nothing connects, and no handshake starts.
foreach (['tls', 'tlsv1.3', 'tcp'] as $p) {
    $s = stream_socket_client("$p://127.0.0.1:1", $e, $m, 0.0, 0);
    var_dump(is_resource($s), $e, $m, stream_get_meta_data($s)['stream_type']);
    fclose($s);
}
