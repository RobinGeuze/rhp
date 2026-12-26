<?php
// tls:// servers and clients sharing sessions: a listener keeps one context
// for the clients it accepts, a callback's $stream is the stream the call
// returns, and tickets that come with a read reach session_new_cb.
// The server is a fork of this process.
$pem = tempnam(sys_get_temp_dir(), 'tls');
file_put_contents($pem, <<<'PEM'
-----BEGIN CERTIFICATE-----
MIIBUDCB96ADAgECAgEHMAoGCCqGSM49BAMCMBgxFjAUBgNVBAMMDXNlc3Npb25z
LnRlc3QwIBcNMjYxMjI1MTA1NjQzWhgPMjEyNjEyMDExMDU2NDNaMBgxFjAUBgNV
BAMMDXNlc3Npb25zLnRlc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAATBbB+g
ouDBOLyf0JkwAu8pay5aKKZZdTaQI3xWDfd+1WshOoMdIqrAPXsk78ZwXrQioBAw
XIVKv3LScufLGHbcozAwLjAeBgNVHREEFzAVgg1zZXNzaW9ucy50ZXN0hwR/AAAB
MAwGA1UdEwQFMAMBAf8wCgYIKoZIzj0EAwIDSAAwRQIhAPPHYe3HY/V3GcpHV41y
YiuwbljZ4PR8s/sqcLUNaNK/AiBDLJDde1eJIVL6e2JxLB11qVakwHIq0ZCT3IBu
s/GkeQ==
-----END CERTIFICATE-----
-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg1xq9lbe16IRXenJg
uUS/R2bPV44qrrKelvgjsNTy7suhRANCAATBbB+gouDBOLyf0JkwAu8pay5aKKZZ
dTaQI3xWDfd+1WshOoMdIqrAPXsk78ZwXrQioBAwXIVKv3LScufLGHbc
-----END PRIVATE KEY-----
PEM);

function server(array $o, int $n, bool $http = false): string
{
    global $pem;
    $o += ['local_cert' => $pem, 'verify_peer' => false, 'session_id_context' => 'cli', 'session_cache' => true];
    $s = stream_socket_server('tls://127.0.0.1:0', $no, $str, STREAM_SERVER_BIND | STREAM_SERVER_LISTEN,
        stream_context_create(['ssl' => $o]));
    if (pcntl_fork()) {
        return stream_socket_get_name($s, false);
    }
    while ($n--) {
        if (!$c = @stream_socket_accept($s, 10)) {
            continue;
        }
        $r = stream_get_meta_data($c)['crypto']['session_reused'] ? 'resumed' : 'new';
        if ($http) {
            while (($l = fgets($c)) !== false && trim($l) !== '');
            fwrite($c, "HTTP/1.0 200 OK\r\nContent-Length: " . strlen($r) . "\r\n\r\n$r");
        } else {
            fwrite($c, "$r\n");
        }
        fclose($c);
    }
    posix_kill(getmypid(), SIGKILL);
}

$verify = ['cafile' => $pem, 'peer_name' => 'sessions.test'];
$ctx = fn(array $o) => stream_context_create(['ssl' => $o + $verify]);
$connect = function (string $to, array $o) use ($ctx) {
    return stream_socket_client("tls://$to", $no, $str, 10, STREAM_CLIENT_CONNECT, $ctx($o));
};

echo "== TLS 1.3\n";
$to = server(['num_tickets' => 1], 2);
$seen = $got = [];
$c = $connect($to, ['session_new_cb' => function ($stream, $session) use (&$seen, &$got) {
    $seen[] = $stream;
    $got[] = $session;
}]);
echo fgets($c);
var_dump($seen === [$c]);
$c = $connect($to, ['session_data' => $got[0]]);
echo fgets($c);

echo "== TLS 1.2\n";
$to = server(['crypto_method' => STREAM_CRYPTO_METHOD_TLSv1_2_SERVER], 5);
$seen = [];
$c = $connect($to, ['session_new_cb' => function ($stream) use (&$seen) {
    $seen[] = $stream;
    var_dump(@fclose($stream), feof($stream));
}]);
echo fgets($c);
var_dump($seen === [$c]);
echo fgets($connect($to, ['session_stream' => $c]));
var_dump(@$connect($to, ['peer_name' => 'other.test', 'session_stream' => $c]));
$held = null;
$throw = function ($stream) use (&$held) {
    $held = $stream;
    throw new DomainException('no session');
};
try {
    $connect($to, ['session_new_cb' => $throw]);
} catch (DomainException $e) {
    // the stream was made all the same
    echo $e->getMessage(), ' ', fgets($held);
}
// a check the callback asks for holds for this handshake
$tighten = fn($stream) => stream_context_set_option($stream, 'ssl', 'peer_name', 'other.test');
var_dump(@$connect($to, ['session_new_cb' => $tighten]));

echo "== https\n";
$to = server(['num_tickets' => 1], 2, true);
$got = [];
var_dump(file_get_contents("https://$to/", false, $ctx(['session_new_cb' => function ($stream, $session) use (&$got) {
    echo 'session_new_cb ', get_resource_type($stream), "\n";
    $got[] = $session;
}])));
var_dump(file_get_contents("https://$to/", false, $ctx(['session_data' => $got[0]])));
foreach ([STREAM_CRYPTO_METHOD_TLSv1_2_SERVER, STREAM_CRYPTO_METHOD_TLSv1_3_SERVER] as $method) {
    $to = server(['num_tickets' => 1, 'crypto_method' => $method], 2, true);
    try {
        file_get_contents("https://$to/", false, $ctx(['session_new_cb' => $throw]));
    } catch (DomainException $e) {
        echo $e->getMessage(), ' ', get_resource_type($held), "\n";
    }
    try {
        fopen("https://$to/", 'r', false, $ctx(['session_new_cb' => $throw]));
    } catch (DomainException $e) {
        echo $e->getMessage(), ' ', get_resource_type($held), ' ', stream_get_contents($held), "\n";
    }
}
$to = server(['crypto_method' => STREAM_CRYPTO_METHOD_TLSv1_2_SERVER], 1, true);
var_dump(@file_get_contents("https://$to/", false, $ctx(['session_new_cb' => $tighten])));

echo "== a server that cannot start\n";
try {
    var_dump(@stream_socket_server('tls://127.0.0.1:0', $no, $str, STREAM_SERVER_BIND | STREAM_SERVER_LISTEN,
        $ctx(['session_get_cb' => 'strlen', 'verify_peer' => false])));
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
while (pcntl_wait($status) > 0);
unlink($pem);
