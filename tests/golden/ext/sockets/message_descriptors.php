<?php
// The descriptors of an SCM_RIGHTS message (php_stream_cast of each stream),
// and the name of a peer whose family is not the one asked for.
set_error_handler(function (int $type, string $message) {
    echo 'Warning: ', $message, "\n";
    return true;
});

socket_create_pair(AF_UNIX, SOCK_DGRAM, 0, $pair);
[$a, $b] = $pair;
socket_set_nonblock($b);

function pass(string $name, array $data): void
{
    global $a, $b;
    echo "== $name\n";
    $sent = socket_sendmsg($a, ['iov' => ['x'], 'control' => [
        ['level' => SOL_SOCKET, 'type' => SCM_RIGHTS, 'data' => $data],
    ]]);
    var_dump($sent);
    if ($sent === false) {
        return;
    }
    $message = ['controllen' => socket_cmsg_space(SOL_SOCKET, SCM_RIGHTS, count($data))];
    socket_recvmsg($b, $message);
    foreach ($message['control'][0]['data'] as $stream) {
        // (the position is shared with the stream that was sent)
        var_dump(stream_get_contents($stream));
        rewind($stream);
        var_dump(stream_get_contents($stream));
    }
}

class Wrapper
{
    public $context;
    public static $inner;
    public function stream_open($path, $mode, $options, &$opened)
    {
        return true;
    }
    public function stream_cast(int $as)
    {
        return self::$inner;
    }
    public function stream_close()
    {
    }
}
stream_wrapper_register('cast', 'Wrapper');

$temp = fopen('php://temp', 'w+');
fwrite($temp, 'hello');
pass('php://temp', [$temp]);
fseek($temp, 0, SEEK_END);
fwrite($temp, ' again');
rewind($temp);
var_dump(stream_get_contents($temp));

$file = tmpfile();
fwrite($file, "one\ntwo\nthree\n");
rewind($file);
fgets($file);
pass('a file with read-ahead', [$file]);

Wrapper::$inner = $file;
pass('a user stream', [fopen('cast://x', 'r')]);
Wrapper::$inner = false;
pass('a user stream without one', [fopen('cast://x', 'r')]);
Wrapper::$inner = fopen('php://memory', 'r');
pass('a user stream on a memory stream', [fopen('cast://x', 'r')]);

$filtered = tmpfile();
stream_filter_append($filtered, 'string.toupper', STREAM_FILTER_READ);
pass('a filtered stream', [$filtered]);

$ref = $a;
pass('a reference to a socket', [&$ref]);

echo "== the interface by reference\n";
$udp = socket_create(AF_INET, SOCK_DGRAM, SOL_UDP);
$index = 4000000000;
var_dump(socket_set_option($udp, IPPROTO_IP, MCAST_JOIN_GROUP, ['group' => '224.0.0.251', 'interface' => &$index]));

echo "== a name of another family\n";
$to = socket_create(AF_INET6, SOCK_DGRAM, SOL_UDP);
$from = socket_create(AF_INET6, SOCK_DGRAM, SOL_UDP);
socket_bind($to, '::1');
socket_bind($from, '::1');
socket_getsockname($to, $address, $port);
socket_getsockname($from, $address, $source);
socket_sendto($from, 'x', 1, 0, '::1', $port);
$message = ['name' => ['family' => AF_INET], 'controllen' => 100];
var_dump(socket_recvmsg($to, $message));
// (the rest of the address did not fit)
var_dump($message['name']['family'] === AF_INET6, $message['name']['port'] === $source);
