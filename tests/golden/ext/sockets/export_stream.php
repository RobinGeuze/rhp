<?php
// The stream socket_export_stream() makes, and SO_LINGER in seconds.
foreach ([[AF_INET, SOCK_STREAM, SOL_TCP], [AF_INET, SOCK_DGRAM, SOL_UDP], [AF_UNIX, SOCK_STREAM, 0], [AF_UNIX, SOCK_DGRAM, 0]] as $a) {
    $s = socket_create(...$a);
    $f = socket_export_stream($s);
    $m = stream_get_meta_data($f);
    echo json_encode([$m['stream_type'], $m['mode'], $m['uri'] ?? null, $m['wrapper_type'] ?? null, $m['blocked']]), "\n";
}
$s = socket_create(AF_INET, SOCK_STREAM, SOL_TCP);
$opt = defined('SO_LINGER_SEC') ? SO_LINGER_SEC : SO_LINGER;
var_dump(socket_set_option($s, SOL_SOCKET, $opt, ['l_onoff' => 1, 'l_linger' => 7]));
$l = socket_get_option($s, SOL_SOCKET, $opt);
var_dump($l['l_onoff'] > 0, $l['l_linger']);
foreach ([5, ['l_onoff' => 1], ['l_onoff' => 1, 'l_linger' => 70000]] as $v) {
    try {
        socket_set_option($s, SOL_SOCKET, $opt, $v);
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
