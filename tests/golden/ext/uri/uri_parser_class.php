<?php
// The uri_parser_class option of filter_var() and of the http, ftp and ssl
// stream contexts.
$parsers = [Uri\Rfc3986\Uri::class, Uri\WhatWg\Url::class, 'parse_url', null];

echo "-- filter_var\n";
foreach (['http://example.com', 'http://exa_mple.com/', "http://b\u{fc}cher.de/", 'http://a b/', 'http://u%zz@h/', 'http://u"@h/', 'HTTPS:h', 'foo:x', 'foo://', 'file:///a',
    'mailto:a@b', '//h/x', 'x', 'http://h:99999/', 'http://1.2.3.400/', 'http://-a-.com/'] as $url) {
    echo $url;
    foreach ($parsers as $p) {
        echo ' ', json_encode(filter_var($url, FILTER_VALIDATE_URL, $p ? ['options' => ['uri_parser_class' => $p]] : 0)),
            json_encode(filter_var($url, FILTER_VALIDATE_URL, ['options' => ['uri_parser_class' => $p], 'flags' => FILTER_FLAG_PATH_REQUIRED | FILTER_NULL_ON_FAILURE]));
    }
    echo "\n";
}
foreach (['', 'Uri\WhatWg\url', "parse_url\0", 1] as $p) {
    try {
        var_dump(filter_var('http://h/', FILTER_VALIDATE_URL, ['options' => ['uri_parser_class' => $p]]));
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}

function attempt(string $what, callable $f): void {
    try {
        echo $what, ': ', json_encode($f()), "\n";
    } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) {
            echo $what, ': ', get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
set_error_handler(function ($n, $m) {
    echo '  ', preg_replace('/(?<=: ).*refused.*/', 'refused', $m), "\n";
    return true;
});

// A port that nothing listens on.
$server = stream_socket_server('tcp://127.0.0.1:0');
$port = parse_url('tcp://' . stream_socket_get_name($server, false), PHP_URL_PORT);
fclose($server);

echo "-- streams\n";
foreach ([...$parsers, 'nope', 1, []] as $p) {
    $name = json_encode($p);
    $ctx = stream_context_create(['http' => ['uri_parser_class' => $p], 'ftp' => ['uri_parser_class' => $p], 'ssl' => ['uri_parser_class' => $p]]);
    foreach (['http://[1/', 'ftp://h:x/', 'ftp://127.0.0.1:' . $port] as $url) {
        attempt($name . ' ' . str_replace($port, 'PORT', $url), fn() => file_get_contents($url, false, $ctx));
    }
    attempt("$name rename", fn() => rename('ftp://a/x', 'ftp://b/x', $ctx));
    attempt("$name rename, bad", fn() => rename('ftp://a/x', 'ftp://b:x/x', $ctx));
    attempt("$name unlink", fn() => unlink('ftp://a:x/x', $ctx));
    attempt("$name mkdir", fn() => mkdir('ftp://a:x/x', context: $ctx));
    attempt("$name stat", fn() => is_dir('ftp://a:x/x'));
    attempt("$name ssl server", fn() => (bool) stream_socket_server('ssl://127.0.0.1:0', $no, $str, STREAM_SERVER_BIND | STREAM_SERVER_LISTEN, $ctx));
    attempt("$name ssl client", fn() => (bool) @stream_socket_client('ssl://127.0.0.1:' . $GLOBALS['port'], $no, $str, 5, STREAM_CLIENT_CONNECT, $ctx));
    attempt("$name tcp client", fn() => (bool) @stream_socket_client('tcp://127.0.0.1:' . $GLOBALS['port'], $no, $str, 5, STREAM_CLIENT_CONNECT, $ctx));
}

echo "-- the peer's name\n";
// Whether the parser reads a host in "127.0.0.1:port".
$key = openssl_pkey_new(['private_key_bits' => 2048]);
$cert = openssl_csr_sign(openssl_csr_new(['commonName' => '127.0.0.1'], $key), null, $key, 1);
$pem = tempnam(sys_get_temp_dir(), 'uri');
openssl_x509_export($cert, $certText);
openssl_pkey_export($key, $keyText);
file_put_contents($pem, $certText . $keyText);
foreach ($parsers as $p) {
    $server = stream_socket_server('tcp://127.0.0.1:0', $no, $str, STREAM_SERVER_BIND | STREAM_SERVER_LISTEN, stream_context_create(['ssl' => ['local_cert' => $pem]]));
    $client = stream_socket_client('tcp://' . stream_socket_get_name($server, false), $no, $str, 5, STREAM_CLIENT_CONNECT,
        stream_context_create(['ssl' => ['uri_parser_class' => $p, 'cafile' => $pem]]));
    $peer = stream_socket_accept($server);
    stream_set_blocking($client, false);
    stream_set_blocking($peer, false);
    $done = [0, 0];
    set_error_handler(function ($n, $m) {
        echo '  ', strtok($m, "\n"), "\n";
        return true;
    });
    for ($i = 0; $i < 10000 && $done[0] === 0; $i++) {
        $done[0] = stream_socket_enable_crypto($client, true, STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT);
        if ($done[0] === 0 && $done[1] === 0) {
            $done[1] = stream_socket_enable_crypto($peer, true, STREAM_CRYPTO_METHOD_TLSv1_2_SERVER);
        }
    }
    restore_error_handler();
    echo json_encode($p), ': ', json_encode($done[0]), "\n";
}
unlink($pem);
