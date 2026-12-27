<?php
// SoapClient's HTTP against a server this test plays: what php-src's own
// tests do not do (redirects, digest authentication, chunked and compressed
// bodies, kept and lost connections, cookies, proxies, TLS).
const E11 = 'http://schemas.xmlsoap.org/soap/envelope/';
function answer(string $value): string {
    return '<e:Envelope xmlns:e="' . E11 . '"><e:Body><r><return>' . $value . '</return></r></e:Body></e:Envelope>';
}
function reply(string $body, string $status = '200 OK', string $headers = ''): string {
    return "HTTP/1.1 $status\r\nContent-Type: text/xml\r\n{$headers}Content-Length: " . strlen($body) . "\r\n\r\n$body";
}

$key = openssl_pkey_new(['private_key_type' => OPENSSL_KEYTYPE_EC, 'curve_name' => 'prime256v1']);
$crt = openssl_csr_sign(openssl_csr_new(['commonName' => 'localhost'], $key), null, $key, 2);
openssl_x509_export($crt, $pem);
openssl_pkey_export($key, $keypem);
$cert = tempnam(sys_get_temp_dir(), 'soap');
file_put_contents($cert, $pem . $keypem);

/** A server that sends what $script says to one request after the other;
 *  null closes the connection. Each request is logged. */
function serve(array $script, bool $tls = false, bool $proxy = false): int {
    global $pids, $cert, $log;
    $ctx = stream_context_create(['ssl' => ['local_cert' => $cert]]);
    $listen = stream_socket_server('tcp://127.0.0.1:0', context: $ctx);
    $name = stream_socket_get_name($listen, false);
    $port = (int) substr($name, strrpos($name, ':') + 1);
    file_put_contents($log, '');
    if ($pid = pcntl_fork()) { $pids[] = $pid; return $port; }
    $c = null;
    foreach ($script as $r) {
        if ($r === null) { fclose($c); $c = null; continue; }
        if (!$c) {
            $c = stream_socket_accept($listen);
            file_put_contents($log, "[connection]\n", FILE_APPEND);
            if ($proxy) {
                $head = '';
                while (($line = fgets($c)) !== false && $line !== "\r\n") { $head .= $line; }
                file_put_contents($log, $head, FILE_APPEND);
                fwrite($c, "HTTP/1.1 200 go\r\n\r\n");
            }
            if ($tls) { stream_socket_enable_crypto($c, true, STREAM_CRYPTO_METHOD_TLS_SERVER); }
        }
        $head = '';
        while (($line = fgets($c)) !== false && $line !== "\r\n") { $head .= $line; }
        if (preg_match('/Content-Length: (\d+)/', $head, $m)) {
            $body = stream_get_contents($c, (int) $m[1]);
            if (str_contains($head, 'Content-Encoding: gzip')) { $body = 'gz:' . gzdecode($body); }
            if (str_contains($head, 'Content-Encoding: deflate')) { $body = 'zz:' . gzuncompress($body); }
            preg_match('~<ns1:(\w+)~', $body, $f);
            $head .= '-> ' . substr($body, 0, 3) . ' ' . ($f[1] ?? '?') . "\n";
        }
        file_put_contents($log, $head, FILE_APPEND);
        fwrite($c, $r);
    }
    posix_kill(posix_getpid(), SIGKILL);
}

function show(int ...$ports): void {
    global $log, $pids;
    foreach ($pids as $p) { pcntl_waitpid($p, $s); }
    $pids = [];
    $t = str_replace(PHP_VERSION, 'VERSION', file_get_contents($log));
    foreach ($ports as $i => $p) { $t = str_replace(":$p", ":PORT$i", $t); }
    echo preg_replace(['/cnonce="\w+"/', '/response="\w+"/', '/Content-Length: \d+/'], ['cnonce="C"', 'response="R"', 'Content-Length: N'], str_replace("\r", '', $t)), "\n";
}

function client(int $port, array $options = [], string $scheme = 'http'): SoapClient {
    return new SoapClient(null, ['uri' => 'urn:t', 'location' => "$scheme://127.0.0.1:$port/a/b?c=d#e", 'trace' => true, 'user_agent' => 'test'] + $options);
}
function call(SoapClient $c, string $f = 'f'): void {
    try { var_dump($c->$f()); } catch (SoapFault $e) { echo $e->faultcode, ': ', $e->getMessage(), "\n"; }
}
set_error_handler(function ($no, $msg) { echo "  [$no] $msg\n"; return true; });
$log = tempnam(sys_get_temp_dir(), 'soap');
$pids = [];

echo "== one connection, cookies\n";
$p = serve([reply(answer('one'), '200 OK', "Set-Cookie: a=1; path=/a; secure\r\nSet-Cookie: b=2\r\nset-cookie: c=3; domain=.0.0.1; path=/a/b\r\nSet-Cookie: d=4; path=/no\r\nSet-Cookie: bad\r\n"), reply(answer('two'))]);
$c = client($p);
call($c); $c->__setCookie('mine', 'x'); $c->__setCookie('b'); call($c, 'g');
var_dump($c->__getCookies());
echo str_replace("\r", '', $c->__getLastResponseHeaders());
show($p);

echo "== the server closes\n";
$p = serve([reply(answer('one'), '200 OK', "Connection: close\r\n"), null, "HTTP/1.0 200 OK\r\n\r\n" . answer('to the end'), null, reply(answer('three')), null, reply(answer('four'))]);
$c = client($p);
call($c); call($c); call($c); usleep(100000); call($c);
show($p);

echo "== chunked\n";
$b = answer('chunks');
$chunks = fn($end) => "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n" . dechex(20) . ";x=y\r\n" . substr($b, 0, 20) . "\r\n" . strtoupper(dechex(strlen($b) - 20)) . "\r\n" . substr($b, 20) . "\r\n" . $end;
$p = serve([$chunks("0\r\nTrailer: x\r\n\r\n"), $chunks("zz\r\n"), null, $chunks("5\r\n12345XX"), null]);
$c = client($p);
call($c); call($c); call($c);
show($p);

echo "== compressed\n";
$b = answer('small');
$p = serve([reply(gzencode($b), '200 OK', "Content-Encoding: gzip\r\n"), reply(gzcompress($b), '200 OK', "Content-Encoding: deflate\r\n"), reply($b, '200 OK', "Content-Encoding: br\r\n"), reply('x', '200 OK', "Content-Encoding: gzip\r\n")]);
$c = client($p, ['compression' => SOAP_COMPRESSION_ACCEPT | SOAP_COMPRESSION_GZIP | 5]);
call($c); call($c); call($c); call($c);
show($p);
$p = serve([reply($b)]);
call(client($p, ['compression' => SOAP_COMPRESSION_DEFLATE | 12]));
show($p);

echo "== redirects\n";
$p = serve([reply('', '302 Found', "Location: c?x\r\n"), reply('', '301 Moved', "Location: /top\r\n"), reply(answer('there')), reply('', '303 Other', "Location: ftp://x/\r\n"), null]);
$c = client($p);
call($c); call($c);
show($p);
$p = serve(array_fill(0, 3, reply('', '302 Found', "Location: again\r\n")));
call(client($p, ['stream_context' => stream_context_create(['http' => ['max_redirects' => 3]])]));
show($p);

echo "== authentication\n";
$p = serve([reply(answer('basic'))]);
call(client($p, ['login' => 'me', 'password' => 'secret']));
show($p);
foreach (['Digest realm="r", nonce="n", qop="auth", opaque="o"', 'Digest realm=r,nonce="n", algorithm="MD5-sess"', 'Digest', 'Basic realm="r"'] as $h) {
    $deny = reply('no', '401 Denied', "WWW-Authenticate: $h\r\n");
    $p = serve(str_contains($h, 'nonce') ? [$deny, reply(answer('digest')), reply(answer('again'))] : [$deny, reply(answer('next'))]);
    $c = client($p, ['login' => 'me', 'password' => 'secret', 'authentication' => SOAP_AUTHENTICATION_DIGEST]);
    call($c); call($c);
    show($p);
}

echo "== errors\n";
$fault = '<e:Envelope xmlns:e="' . E11 . '"><e:Body><e:Fault><faultcode>e:Server</faultcode><faultstring>it broke</faultstring><detail><why>so</why></detail></e:Fault></e:Body></e:Envelope>';
$p = serve([reply($fault, '500 Internal'), reply('<html>', '404 Not Found here'), reply('', '503 Busy'), "HTTP/1.1 400 Bad\r\nContent-Length: 7\r\n\r\n\n<?xml ", "HTTP/1.1 100 Continue\r\n\r\n" . reply(answer('after 100')), "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\n\r\n", null, "HTTP/1.1 200 OK\r\nContent-Length: -5\r\n\r\n", null, "junk", null, reply('')]);
$c = client($p);
for ($i = 0; $i < 9; $i++) { call($c); }
show($p);
$p = serve(["HTTP/1.1 200 OK\r\nContent-Length: 50000\r\n\r\n<short", null]);
call(client($p));
show($p);

echo "== context, versions\n";
$ctx = stream_context_create(['http' => ['header' => "X-One: 1\r\n  X-Two : 2\r\nHost: evil\r\nCookie: k=v\r\nAuthorization: Basic x\r\nnocolon", 'protocol_version' => 1.0, 'user_agent' => 'ctx', 'content_type' => 'a/b']]);
$p = serve([reply(answer('1.0')), null, reply(answer('1.2'))]);
call(client($p, ['stream_context' => $ctx]));
ini_set('user_agent', "ini\r\nX-Evil: 1");
$c = new SoapClient(null, ['uri' => 'urn:t', 'location' => "http://127.0.0.1:$p/", 'soap_version' => SOAP_1_2, 'keep_alive' => false, 'stream_context' => stream_context_create(['http' => ['header' => ['X-A: 1', 'X-B: 2']]])]);
call($c);
show($p);

echo "== proxy\n";
$p = serve([reply(answer('proxied'))]);
$c = new SoapClient(null, ['uri' => 'urn:t', 'location' => 'http://example.invalid/x', 'proxy_host' => '127.0.0.1', 'proxy_port' => $p, 'proxy_login' => 'pl', 'proxy_password' => 'pp', 'user_agent' => 'test']);
call($c);
show($p);

echo "== TLS\n";
$ssl = ['stream_context' => stream_context_create(['ssl' => ['verify_peer' => false, 'verify_peer_name' => false]])];
$p = serve([reply(answer('safe'), '200 OK', "Set-Cookie: s=1; secure\r\n"), reply(answer('kept'))], tls: true);
$c = client($p, $ssl, 'https');
call($c); call($c);
show($p);
$p = serve([reply(answer('tunnel'))], tls: true, proxy: true);
call(new SoapClient(null, ['uri' => 'urn:t', 'location' => 'https://example.invalid/x', 'proxy_host' => '127.0.0.1', 'proxy_port' => $p, 'proxy_login' => 'pl', 'proxy_password' => 'pp', 'user_agent' => 'test'] + $ssl));
show($p);

echo "== no server\n";
$l = stream_socket_server('tcp://127.0.0.1:0'); $p = (int) substr(strrchr(stream_socket_get_name($l, false), ':'), 1); fclose($l);
call(client($p));
foreach (['', 'nothing', 'ftp://x/', 'http://'] as $u) { $c = new SoapClient(null, ['uri' => 'u', 'location' => $u]); call($c); }
$c = client($p, ['exceptions' => false]);
$r = $c->f(); var_dump(is_soap_fault($r), $r->getMessage());

echo "== WSDL over HTTP\n";
$wsdl = '<definitions xmlns="http://schemas.xmlsoap.org/wsdl/" xmlns:t="urn:w" xmlns:s="http://schemas.xmlsoap.org/wsdl/soap/" xmlns:x="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:w">
<message name="q"><part name="n" type="x:int"/></message><message name="a"><part name="return" type="x:string"/></message>
<portType name="p"><operation name="say"><input message="t:q"/><output message="t:a"/></operation><operation name="tell"><input message="t:q"/></operation></portType>
<binding name="b" type="t:p"><s:binding style="rpc" transport="http://schemas.xmlsoap.org/soap/http"/>
<operation name="say"><s:operation soapAction="urn:say"/><input><s:body use="literal" namespace="urn:w"/></input><output><s:body use="literal" namespace="urn:w"/></output></operation>
<operation name="tell"><s:operation soapAction="urn:tell"/><input><s:body use="literal" namespace="urn:w"/></input></operation></binding>
<service name="v"><port name="o" binding="t:b"><s:address location="LOCATION"/></port></service></definitions>';
$s = serve([reply(answer('said')), reply(''), null, reply(answer('waited'))]);
$slog = $log; $spids = $pids; $pids = []; $log = tempnam(sys_get_temp_dir(), 'soap');
$p = serve([reply(str_replace('LOCATION', "http://127.0.0.1:$s/svc", $wsdl))]);
$c = new SoapClient("http://127.0.0.1:$p/x.wsdl", ['login' => 'me', 'password' => 'pw', 'cache_wsdl' => WSDL_CACHE_NONE, 'trace' => true, 'user_agent' => 'test', 'features' => 0]);
var_dump($c->__getFunctions());
show($p);
unlink($log); $log = $slog; $pids = $spids;
var_dump($c->say(5), $c->tell(6)); echo $c->__getLastRequest();
$c = new SoapClient(null, ['uri' => 'urn:t', 'location' => "http://127.0.0.1:$s/", 'user_agent' => 'test', 'features' => SOAP_WAIT_ONE_WAY_CALLS]);
call($c);
show($s);
unlink($log);
unlink($cert);
