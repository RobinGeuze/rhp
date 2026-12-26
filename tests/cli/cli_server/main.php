<?php
// rhp -S (php's built-in web server) with a router: requests over raw
// sockets, then the server's log with times and ports masked.
$doc = __DIR__ . '/doc';
$log = sys_get_temp_dir() . '/rhp-cli-server-' . getmypid() . '.log';
// A bad setting is reported in the log, once, and not to a client.
$proc = proc_open([PHP_BINARY, '-n', '-d', 'log_errors=1', '-d', 'session.gc_divisor=0', '-d', 'post_max_size=100', '-t', $doc, '-S', '127.0.0.1:0', 'router.php'],
    [0 => ['pipe', 'r'], 1 => ['file', $log, 'w'], 2 => ['redirect', 1]], $pipes, $doc);
$addr = null;
for ($i = 0; $i < 100 && $addr === null; $i++) {
    usleep(50000);
    if (preg_match('/Development Server \(http:\/\/(\S+)\) started/', file_get_contents($log), $m)) {
        $addr = $m[1];
    }
}
function mask(string $s): string {
    $s = preg_replace('/^Date: .*\r\n/m', "Date: X\r\n", $s);
    $s = preg_replace('/127\.0\.0\.1:\d+/', '127.0.0.1:P', $s);
    // An error page's reason is whatever errno held (php's too varies).
    $s = preg_replace('/(\[[45]\d\d\]: \S+ \S+) - .*/', '$1 - E', $s);
    return preg_replace('/^\[[^\]]+\]/m', '[T]', $s);
}
function req(string $addr, string $request): void {
    $fp = stream_socket_client("tcp://$addr");
    fwrite($fp, $request);
    echo mask(stream_get_contents($fp)), "\n-----\n";
    fclose($fp);
}
$h = "Host: 127.0.0.1\r\n";
req($addr, "GET /hello?x=1 HTTP/1.1\r\n{$h}\r\n");
req($addr, "GET /sub/s.php/more?a=b HTTP/1.1\r\n{$h}X-A.B: 1\r\nX-A.B: 2\r\n\r\n");
req($addr, "GET /a.css HTTP/1.0\r\n\r\n");
req($addr, "GET /gone.txt HTTP/1.1\r\n{$h}\r\n");
req($addr, "GET /sub/n.php HTTP/1.1\r\n{$h}\r\n");
req($addr, "GET /sub/p.php HTTP/1.1\r\n{$h}\r\n");
req($addr, "GET /sub/f.php HTTP/1.1\r\n{$h}\r\n");
req($addr, "GET /sub/w.php HTTP/1.1\r\n{$h}\r\n");
// A NUL ends the path stat() sees: 400, not the file or a fallback.
req($addr, "GET /sub/s.php%00.txt HTTP/1.1\r\n{$h}\r\n");
// A request target that arrives in pieces; two requests at once, which are
// refused.
$fp = stream_socket_client("tcp://$addr");
foreach (['GET /su', 'b/../su', 'b/s.p', "hp/mo", "re?a=", "b HTTP/1.1\r\n{$h}\r\n"] as $piece) {
    fwrite($fp, $piece);
    usleep(20000);
}
echo mask(stream_get_contents($fp)), "\n-----\n";
fclose($fp);
req($addr, "GET /a.css HTTP/1.1\r\n{$h}\r\nGET /sub/s.php HTTP/1.1\r\n{$h}\r\n");
req($addr, "SMURF / HTTP/1.1\r\n{$h}\r\n");
req($addr, "GET / XTTP/1.1\r\n\r\n");
// QUERY has a body; a header named by a number keeps a string key.
$body = "/sub/body.php HTTP/1.1\r\n{$h}";
req($addr, "QUERY {$body}123: 4\r\nContent-Length: 3\r\n\r\nabc");
// Expect: 100-continue, answered before the body is sent; a body above
// post_max_size is refused instead (413), also a chunked one.
$fp = stream_socket_client("tcp://$addr");
fwrite($fp, "POST {$body}Expect: 100-continue\r\nContent-Length: 5\r\n\r\n");
echo fgets($fp), fgets($fp);
fwrite($fp, 'later');
echo mask(stream_get_contents($fp)), "\n-----\n";
fclose($fp);
req($addr, "POST {$body}Expect: 100-continue\r\nContent-Length: 101\r\n\r\n");
req($addr, "POST {$body}Transfer-Encoding: chunked\r\n\r\n65\r\n" . str_repeat('x', 101) . "\r\n0\r\n\r\n");
// What a proxy in front could read differently: the length given twice or
// with an encoding, bad lengths, bare line feeds, a header that is too long.
$chunked = "5\r\nhello\r\n0\r\n\r\n";
req($addr, "POST {$body}Content-Length: 3\r\nContent-Length: 5\r\n\r\nhello");
req($addr, "POST {$body}Content-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n$chunked");
req($addr, "POST {$body}Transfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n$chunked");
req($addr, "POST {$body}Transfer-Encoding: xchunked\r\nContent-Length: 5\r\n\r\nhello");
req($addr, "POST {$body}Content-Length: 5, 5\r\n\r\nhello");
req($addr, "POST {$body}Content-Length: 99999999999999999999\r\n\r\nhello");
req($addr, "GET /sub/body.php HTTP/1.1\nHost: h\nX: 1\n\n");
req($addr, "GET {$body}X: " . str_repeat('a', 90000) . "\r\n\r\n");
usleep(200000);
proc_terminate($proc);
proc_close($proc);
echo mask(file_get_contents($log));
unlink($log);
