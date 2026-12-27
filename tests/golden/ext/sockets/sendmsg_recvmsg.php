<?php
// socket_sendmsg(), socket_recvmsg(), socket_cmsg_space() and the option
// values that are arrays: what is converted, and the path to what is not.
// (Errno texts, structure sizes and most constants differ by platform.)

function show(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
set_error_handler(function (int $type, string $message) {
    echo 'Warning: ', $message, "\n";
    return true;
});

socket_create_pair(AF_UNIX, SOCK_DGRAM, 0, $pair);
[$a, $b] = $pair;
socket_set_nonblock($b);
$udp = socket_create(AF_INET, SOCK_DGRAM, SOL_UDP);
$closed = socket_create(AF_INET, SOCK_DGRAM, SOL_UDP);
socket_close($closed);

echo "== a message\n";
var_dump(socket_sendmsg($a, ['iov' => ['hello ', 42, ' ', true]]));
$message = ['name' => [], 'buffer_size' => 100, 'controllen' => 64];
var_dump(socket_recvmsg($b, $message));
// (an unnamed peer is null on Linux, an empty path on macOS)
unset($message['name']);
var_dump($message);

echo "== descriptors\n";
$rights = fn ($data) => ['iov' => ['x'], 'control' => [
    ['level' => SOL_SOCKET, 'type' => SCM_RIGHTS, 'data' => $data],
]];
$null = fopen('/dev/null', 'r');
var_dump(socket_sendmsg($a, $rights([$udp, $null])));
$message = ['controllen' => socket_cmsg_space(SOL_SOCKET, SCM_RIGHTS, 2)];
var_dump(socket_recvmsg($b, $message));
[$socket, $stream] = $message['control'][0]['data'];
var_dump($socket instanceof Socket, socket_get_option($socket, SOL_SOCKET, SO_TYPE) === SOCK_DGRAM);
var_dump(get_resource_type($stream), fread($stream, 1));

echo "== what cannot be sent\n";
foreach ([
    ['iov' => 1],
    ['name' => 1],
    ['name' => ['family' => 'x']],
    ['name' => ['family' => []]],
    ['name' => ['family' => AF_INET]],
    ['name' => ['family' => 9999]],
    ['name' => ['family' => PHP_INT_MAX]],
    ['name' => ['path' => '']],
    ['control' => 1],
    ['control' => [1]],
    ['control' => [['level' => 'z']]],
    ['control' => [['level' => SOL_SOCKET, 'type' => SCM_RIGHTS]]],
    $rights(1),
    $rights([]),
    $rights([$a, 5]),
    $rights([$closed]),
    $rights([fopen('php://memory', 'r')]),
    $rights([stream_context_create()]),
] as $bad) {
    show(fn () => socket_sendmsg($a, $bad));
}
show(fn () => socket_sendmsg($udp, ['name' => ['addr' => '127.0.0.1', 'port' => 65536]]));
show(fn () => socket_sendmsg($udp, ['name' => ['addr' => "127.0.0.1\0", 'port' => 9]]));
show(fn () => socket_sendmsg($a, [], PHP_INT_MAX));
show(fn () => socket_sendmsg($closed, []));

echo "== what cannot be received\n";
foreach ([
    [],
    ['controllen' => 0],
    ['controllen' => -1],
    ['controllen' => 'x'],
    ['controllen' => 10, 'buffer_size' => -1],
    ['controllen' => 10, 'buffer_size' => 104857601],
] as $bad) {
    show(function () use ($b, $bad) {
        return socket_recvmsg($b, $bad);
    });
}

echo "== socket_cmsg_space\n";
var_dump(socket_cmsg_space(SOL_SOCKET, SCM_RIGHTS, 5) >= socket_cmsg_space(SOL_SOCKET, SCM_RIGHTS) + 20);
show(fn () => socket_cmsg_space(SOL_SOCKET, SCM_RIGHTS, -1));
show(fn () => socket_cmsg_space(SOL_SOCKET, SCM_RIGHTS, PHP_INT_MAX));
show(fn () => socket_cmsg_space(PHP_INT_MIN, 1));
show(fn () => socket_cmsg_space(12345, 6789));

echo "== options\n";
foreach ([1, [], ['group' => '224.0.0.251', 'interface' => -1], ['group' => '224.0.0.251', 'interface' => 'no such']] as $value) {
    show(fn () => socket_set_option($udp, IPPROTO_IP, MCAST_JOIN_GROUP, $value));
}
show(fn () => socket_setopt($udp, IPPROTO_IP, MCAST_LEAVE_GROUP, null));
show(fn () => socket_set_option($a, IPPROTO_IP, MCAST_JOIN_GROUP, ['group' => '224.0.0.251']));
foreach ([-1, 0, '7', 256] as $ttl) {
    show(fn () => socket_set_option($udp, IPPROTO_IP, IP_MULTICAST_TTL, $ttl));
    show(fn () => socket_get_option($udp, IPPROTO_IP, IP_MULTICAST_TTL));
}
show(fn () => socket_set_option($udp, IPPROTO_IP, IP_MULTICAST_IF, 0));
show(fn () => socket_get_option($udp, IPPROTO_IP, IP_MULTICAST_IF));
show(fn () => socket_set_option($udp, IPPROTO_IP, IP_MULTICAST_IF, 'no such'));

echo "== the rest of php 8.6\n";
show(fn () => socket_recvfrom($udp, $data, 10, 0, $address));
$code = null;
var_dump(socket_addrinfo_lookup('127.0.0.1', 'no such service', [], $code), $code !== 0 && is_int($code));
var_dump(count(socket_addrinfo_lookup('127.0.0.1', '80', ['ai_family' => AF_UNSPEC, 'ai_socktype' => SOCK_STREAM], $code)));
show(fn () => socket_import_stream(stream_context_create()));
