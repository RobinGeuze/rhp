<?php
// rhp -S with a router or script that does not open (missing, or outside
// open_basedir) or compile: a primary script, not one the router required.
// php://fd/ is php-cli's alone.
function serve(array $ini, ?string $router, array $paths): void {
    $log = sys_get_temp_dir() . '/rhp-cli-unopened-' . getmypid() . '.log';
    $cmd = [PHP_BINARY, '-n', '-d', 'include_path=.', '-d', 'html_errors=0'];
    foreach ($ini as $i) { array_push($cmd, '-d', $i); }
    array_push($cmd, '-t', 'doc', '-S', '127.0.0.1:0');
    if ($router !== null) { $cmd[] = $router; }
    $proc = proc_open($cmd, [0 => ['pipe', 'r'], 1 => ['file', $log, 'w'], 2 => ['redirect', 1]], $pipes, __DIR__);
    $addr = null;
    for ($i = 0; $i < 200 && $addr === null; $i++) {
        usleep(50000);
        if (preg_match('/Development Server \(http:\/\/(\S+)\) started/', file_get_contents($log), $m)) {
            $addr = $m[1];
        }
    }
    echo "=== ", implode(' ', $ini), " router: ", $router ?? 'none', "\n";
    foreach ($paths as $p) {
        $fp = stream_socket_client("tcp://$addr");
        fwrite($fp, "GET $p HTTP/1.1\r\nHost: h\r\n\r\n");
        [$head, $body] = explode("\r\n\r\n", stream_get_contents($fp), 2) + [1 => 'no body'];
        echo "--- $p: ", strtok($head, "\r"), "\n", $body;
        fclose($fp);
    }
    usleep(100000);
    proc_terminate($proc);
    proc_close($proc);
    foreach (file($log) as $l) {
        if (preg_match('/ (\[\d+\]: .*)/', $l, $m)) { echo "log: $m[1]\n"; }
    }
    unlink($log);
}
serve([], 'gone.php', ['/index.php', '/a.txt']);
serve([], 'router.php', ['/sub/bad.php', '/sub/exit.php', '/sub/s.php']);
serve(['open_basedir=' . __DIR__ . '/doc/sub'], null, ['/index.php', '/sub/s.php']);
serve(['open_basedir=' . __DIR__ . '/doc/sub'], 'router.php', ['/sub/s.php']);
serve(['open_basedir=' . __DIR__ . '/doc/sub:' . __DIR__ . '/router.php'], 'router.php', ['/index.php', '/sub/s.php']);
