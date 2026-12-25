<?php
// TLS session resumption, pre-shared keys and early data between two streams
// of this process: the callbacks run inside the handshake.
use Openssl\{Psk, Session};

const V12 = [STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT, STREAM_CRYPTO_METHOD_TLSv1_2_SERVER];
const V13 = [STREAM_CRYPTO_METHOD_TLSv1_3_CLIENT, STREAM_CRYPTO_METHOD_TLSv1_3_SERVER];

$pem = tempnam(sys_get_temp_dir(), 'tls');
register_shutdown_function(fn() => unlink($pem));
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

/** Both ends' result, and the streams. */
function shake(array $method, array $client, array $server, $parent = null): array
{
    global $pem;
    $client += ['cafile' => $pem, 'peer_name' => 'sessions.test'];
    if ($client['cafile'] === null) {
        unset($client['cafile']);
    }
    $server += ['local_cert' => $pem, 'verify_peer' => false];
    if ($server['local_cert'] === null) {
        unset($server['local_cert']);
    }
    // (an accepted stream has the context of its server)
    $listen = stream_socket_server('tcp://127.0.0.1:0', $no, $str, STREAM_SERVER_BIND | STREAM_SERVER_LISTEN,
        stream_context_create(['ssl' => $server]));
    $c = stream_socket_client('tcp://' . stream_socket_get_name($listen, false), $no, $str, 5,
        STREAM_CLIENT_CONNECT, stream_context_create(['ssl' => $client]));
    $s = stream_socket_accept($listen, 5);
    stream_set_blocking($c, false);
    stream_set_blocking($s, false);
    $done = [0, 0];
    for ($i = 0; $i < 5000 && ($done[0] === 0 || $done[1] === 0); $i++) {
        foreach ([1, 0] as $end) {
            if ($done[$end] !== 0) {
                continue;
            }
            try {
                $done[$end] = $end
                    ? stream_socket_enable_crypto($s, true, $method[1], $parent)
                    : stream_socket_enable_crypto($c, true, $method[0]);
            } catch (Throwable $e) {
                echo $end ? 'server' : 'client', ' threw ', get_class($e), ': ', $e->getMessage(),
                    $e->getPrevious() ? ' after ' . $e->getPrevious()->getMessage() : '', "\n";
                $done[$end] = 'threw';
            }
            if ($done[$end] !== 0 && $done[$end] !== true) {
                // let the other end see it
                stream_socket_shutdown($end ? $s : $c, STREAM_SHUT_WR);
            }
        }
        usleep(200);
    }
    return [$done[0], $done[1], $c, $s];
}

function talk($c, $s): string
{
    fwrite($s, "hello\n");
    $line = '';
    for ($i = 0; $i < 5000 && $line === ''; $i++) {
        $line = (string) fgets($c);
        usleep(200);
    }
    // whatever came with it has been seen
    stream_socket_get_crypto_status($c);
    return trim($line);
}

function show(string $what, array $r): void
{
    [$cd, $sd, $c, $s] = $r;
    echo $what, ': client ', json_encode($cd), ', server ', json_encode($sd);
    $m = stream_get_meta_data($c)['crypto'] ?? null;
    if ($m) {
        echo ', ', $m['protocol'], $m['session_reused'] ? ' resumed' : ' new',
            isset($m['early_data']) ? ' early data ' . $m['early_data'] : '';
    }
    $m = stream_get_meta_data($s)['crypto'] ?? null;
    if (isset($m['early_data'])) {
        echo ', server early data ', $m['early_data'];
    }
    echo "\n";
}

$quiet = fn(callable $f) => (function () use ($f) {
    set_error_handler(function ($n, $m) {
        // (the OpenSSL text depends on its version)
        echo 'warning: ', strtok($m, "\n"), "\n";
        return true;
    });
    try {
        return $f();
    } finally {
        restore_error_handler();
    }
})();

foreach (['1.2' => V12, '1.3' => V13] as $name => $v) {
    echo "== TLS $name tickets\n";
    $cache = ['session_id_context' => 'golden', 'session_cache' => true];
    $got = [];
    $keep = ['session_new_cb' => function ($stream, $session) use (&$got) {
        echo 'session_new_cb ', get_resource_type($stream), ' ', get_class($session), ' ', $session->getProtocol(), "\n";
        $got[] = $session;
    }];
    $first = shake($v, $keep, $cache + ['num_tickets' => 1]);
    show('first', $first);
    var_dump(talk($first[2], $first[3]), count($got), $got[0]->isResumable(), $got[0]->hasTicket());
    $r = shake($v, ['session_data' => $got[0]], [], $first[3]);
    show('resumed', $r);
    var_dump(talk($r[2], $r[3]));
    show('exported', shake($v, ['session_data' => Session::import($got[0]->export())], [], $first[3]));
    show('null', shake($v, ['session_data' => null], [], $first[3]));
    show('another server', shake($v, ['session_data' => $got[0]], $cache));

    echo "-- the peer is verified on resumption too\n";
    $quiet(function () use ($v, $got, $first, $cache) {
        show('wrong name', shake($v, ['session_data' => $got[0], 'peer_name' => 'other.test'], [], $first[3]));
        show('wrong fingerprint', shake($v, ['session_data' => $got[0], 'peer_fingerprint' => str_repeat('0', 40)], [], $first[3]));
        $unverified = [];
        $any = shake($v, [
            'verify_peer' => false, 'verify_peer_name' => false, 'cafile' => null,
            'session_new_cb' => function ($stream, $session) use (&$unverified) { $unverified[] = $session; },
        ], $cache + ['num_tickets' => 1]);
        show('unverified', $any);
        talk($any[2], $any[3]);
        [$done] = shake($v, ['session_data' => $unverified[0], 'cafile' => __FILE__, 'verify_peer' => true], [], $any[3]);
        var_dump($done);
    });
}

echo "== the server's own cache\n";
$store = [];
$own = [
    'session_id_context' => 'golden',
    'session_new_cb' => function ($stream, $session) use (&$store) { $store[$session->id] = $session; echo "stored\n"; },
    'session_get_cb' => function ($stream, $id) use (&$store) { echo isset($store[$id]) ? "found\n" : "unknown\n"; return $store[$id] ?? null; },
];
$got = [];
$first = shake(V12, $keep, $own);
show('first', $first);
show('second', shake(V12, ['session_data' => $got[0]], [], $first[3]));
$store = [];
show('forgotten', shake(V12, ['session_data' => $got[0]], [], $first[3]));

echo "== a stream in its callback\n";
$r = $quiet(fn() => shake(V12, ['session_new_cb' => function ($stream) {
    var_dump(stream_get_meta_data($stream)['blocked'], isset(stream_get_meta_data($stream)['crypto']));
    var_dump(fclose($stream));
}], $cache));
show('closed', $r);
var_dump(talk($r[2], $r[3]));

echo "== options changed in a callback\n";
$quiet(function () use ($cache) {
    // (session_new_cb runs before the peer's name and fingerprint are checked)
    foreach ([
        'peer_name' => [[], 'other.test'],
        'verify_peer_name' => [['peer_name' => 'other.test', 'verify_peer_name' => false], true],
        'peer_fingerprint' => [[], str_repeat('0', 40)],
        'capture_peer_cert' => [[], true],
    ] as $name => [$o, $value]) {
        $r = shake(V12, $o + ['session_new_cb' => function ($stream) use ($name, $value) {
            stream_context_set_option($stream, 'ssl', $name, $value);
        }], $cache);
        show($name, $r);
        var_dump(isset(stream_context_get_options($r[2])['ssl']['peer_certificate']));
    }
    // psk_client_cb runs before the certificate is checked
    foreach ([null, false] as $value) {
        [$done] = @shake(V13, ['cafile' => null, 'verify_peer' => true, 'allow_self_signed' => true,
            'psk_client_cb' => function ($stream) use ($value) {
                if ($value !== null) {
                    stream_context_set_option($stream, 'ssl', 'allow_self_signed', $value);
                }
            }], []);
        echo 'allow_self_signed ', json_encode($value), ': ', json_encode($done), "\n";
    }
});

echo "== exceptions\n";
$boom = fn(string $m) => function () use ($m) { throw new DomainException($m); };
$quiet(function () use ($boom, $own, $got) {
    $r = shake(V12, ['session_new_cb' => $boom('client new')], ['session_cache' => true]);
    show('session_new_cb', $r);
    $first = shake(V12, [], array_replace($own, ['session_get_cb' => $boom('get')]));
    show('no lookup', $first);
    show('session_get_cb', shake(V12, ['session_data' => $got[0]], [], $first[3]));
    $first = shake(V12, [], array_replace($own, ['session_get_cb' => fn() => 'text']));
    show('session_get_cb type', shake(V12, ['session_data' => $got[0]], [], $first[3]));
});

echo "== PSK\n";
$key = str_repeat('k', 32);
$psk = fn($k, $i = null) => function ($stream, $identity = null) use ($k, $i) {
    if ($identity !== null) {
        echo "identity $identity\n";
    }
    return new Psk($k, $i);
};
$raw = fn() => (new ReflectionClass(Psk::class))->newInstanceWithoutConstructor();
foreach (['1.2' => V12, '1.3' => V13] as $name => $v) {
    $o = $v === V12 ? ['ciphers' => 'PSK'] : [];
    // no certificate at either end: only the key authenticates
    $o += ['verify_peer' => false, 'verify_peer_name' => false];
    $so = $o + ['local_cert' => null];
    $quiet(function () use ($name, $v, $o, $so, $psk, $key, $boom, $raw) {
        show("PSK $name", $r = shake($v, $o + ['psk_client_cb' => $psk($key, 'me')], $so + ['psk_server_cb' => $psk($key)]));
        var_dump(talk($r[2], $r[3]));
        foreach ([
            'wrong key' => [$psk(str_repeat('x', 32), 'me'), $psk($key)],
            'client throws' => [$boom('no key'), $psk($key)],
            'server throws' => [$psk($key, 'me'), $boom('no key')],
            'client type' => [fn() => 'key', $psk($key)],
            'server type' => [$psk($key, 'me'), fn() => 'key'],
            'no identity' => [$psk($key), $psk($key)],
            'client raw' => [$raw, $psk($key)],
            'server raw' => [$psk($key, 'me'), $raw],
        ] as $what => [$cc, $sc]) {
            [$c, $s, $cs, $ss] = @shake($v, $o + ['psk_client_cb' => $cc], $so + ['psk_server_cb' => $sc]);
            echo "$name $what: ", $c === true ? 'client connected' : 'client refused', ', ',
                $s === true ? 'server connected' : 'server refused', ', ',
                isset(stream_get_meta_data($cs)['crypto']) ? 'active' : 'inactive', "\n";
        }
    });
}

echo "== early data\n";
$got = [];
$early = '';
$server = [
    'session_id_context' => 'golden', 'num_tickets' => 1, 'max_early_data' => 1000,
    'early_data_cb' => function ($stream, $data) use (&$early) { $early .= $data; },
];
$first = shake(V13, $keep + ['early_data' => 'too soon'], $server);
show('no session', $first);
talk($first[2], $first[3]);
var_dump($early);
$r = shake(V13, ['session_data' => $got[0], 'early_data' => 'GET /'], [], $first[3]);
show('sent', $r);
var_dump($early, talk($r[2], $r[3]));
$got = [];
$plain = shake(V13, $keep, ['session_id_context' => 'golden', 'num_tickets' => 1, 'session_cache' => true]);
talk($plain[2], $plain[3]);
$early = '';
$r = shake(V13, ['session_data' => $got[0], 'early_data' => 'GET /'], [], $plain[3]);
show('off by default', $r);
var_dump($early);

echo "== options\n";
foreach ([
    'client' => [
        ['session_data' => 'pem'], ['session_new_cb' => 'nope'], ['psk_client_cb' => 1], ['early_data' => 5],
    ],
    'server' => [
        ['session_get_cb' => 'nope'], ['session_get_cb' => 'strlen'], ['session_id_context' => ''], ['session_id_context' => 5],
        ['session_new_cb' => 'strlen', 'verify_peer' => true, 'cafile' => $pem], ['session_remove_cb' => []],
        ['session_cache' => true, 'session_cache_size' => 0], ['session_cache' => true, 'session_timeout' => -1],
        ['session_cache' => true, 'session_cache_size' => 0, 'session_timeout' => 0],
        ['session_new_cb' => 'strlen', 'session_get_cb' => 'strlen', 'no_ticket' => false],
        // an exception is pending when the later callback is checked
        ['verify_peer' => true, 'cafile' => $pem, 'session_cache' => true, 'psk_server_cb' => 'DateTime::createFromFormat'],
        ['verify_peer' => true, 'cafile' => $pem, 'session_cache' => true, 'psk_server_cb' => 'NoClass::x'],
        ['verify_peer' => true, 'cafile' => $pem, 'session_cache' => true, 'early_data_cb' => ['DateTime', 'nope']],
        ['psk_server_cb' => 'nope'], ['max_early_data' => -1], ['max_early_data' => 1 << 32], ['early_data_cb' => 'nope'],
    ],
] as $end => $list) {
    foreach ($list as $o) {
        $l ??= stream_socket_server('tcp://127.0.0.1:0');
        $x = stream_socket_client('tcp://' . stream_socket_get_name($l, false), $no, $str, 5, STREAM_CLIENT_CONNECT,
            stream_context_create(['ssl' => $o + ['verify_peer' => false]]));
        stream_set_blocking($x, false);
        echo $end, ' ', implode(',', array_keys($o)), ': ';
        try {
            var_dump(stream_socket_enable_crypto($x, true, $end === 'client' ? V13[0] : V13[1]));
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), $e->getPrevious() ? ' after ' . $e->getPrevious()->getMessage() : '', "\n";
        }
    }
}

echo "== numbers that are objects\n";
$quiet(function () use ($l) {
    $o = array_fill_keys(['num_tickets', 'min_proto_version', 'security_level', 'session_cache_size', 'session_timeout', 'max_early_data'], new stdClass);
    $x = stream_socket_client('tcp://' . stream_socket_get_name($l, false), $no, $str, 5, STREAM_CLIENT_CONNECT,
        stream_context_create(['ssl' => $o + ['session_cache' => true, 'verify_peer' => false]]));
    stream_set_blocking($x, false);
    var_dump(stream_socket_enable_crypto($x, true, V13[1]));
});
