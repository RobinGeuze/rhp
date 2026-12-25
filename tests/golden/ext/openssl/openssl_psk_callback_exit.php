<?php
// exit() in a PSK callback: the handshake it runs in fails and says so
// before the shutdown functions run.
ini_set('display_errors', 0);
ini_set('log_errors', 0);
register_shutdown_function(function () {
    echo "shutdown\n", strtok(error_get_last()['message'] ?? 'no error', "\n"), "\n";
});
$pair = function (array $client, array $server): array {
    $o = ['ciphers' => 'PSK', 'verify_peer' => false, 'verify_peer_name' => false];
    $listen = stream_socket_server('tcp://127.0.0.1:0', $no, $str, STREAM_SERVER_BIND | STREAM_SERVER_LISTEN,
        stream_context_create(['ssl' => $server + $o]));
    $c = stream_socket_client('tcp://' . stream_socket_get_name($listen, false), $no, $str, 5,
        STREAM_CLIENT_CONNECT, stream_context_create(['ssl' => $client + $o]));
    $s = stream_socket_accept($listen, 5);
    stream_set_blocking($c, false);
    stream_set_blocking($s, false);
    return [$c, $s];
};
[$c, $s] = $pair(
    ['psk_client_cb' => function () { echo "client\n"; exit("bye\n"); }],
    ['psk_server_cb' => fn() => null],
);
for ($i = 0; $i < 5000; $i++) {
    stream_socket_enable_crypto($c, true, STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT);
    stream_socket_enable_crypto($s, true, STREAM_CRYPTO_METHOD_TLSv1_2_SERVER);
    usleep(200);
}
echo "not reached\n";
