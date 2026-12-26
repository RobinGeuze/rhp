<?php
// rhp -S with PHP_CLI_SERVER_WORKERS: opcache_reset() and
// opcache_invalidate() in one worker reach every worker.
$doc = sys_get_temp_dir() . '/rhp-cli-server-workers-' . getmypid();
mkdir($doc);
file_put_contents("$doc/slow.php", '<?php usleep(400000); echo getmypid(), " ", include __DIR__ . "/lib.php";');
file_put_contents("$doc/reset.php", '<?php echo getmypid(), " "; var_dump(opcache_reset());');
file_put_contents("$doc/invalidate.php", '<?php echo getmypid(), " "; var_dump(opcache_invalidate(__DIR__ . "/lib.php", true));');
file_put_contents("$doc/status.php", '<?php echo getmypid(), " ", opcache_get_status(false)["opcache_statistics"]["manual_restarts"], "\n";');
$ini = [];
foreach (['enable=1', 'enable_cli=1', 'validate_timestamps=0', 'file_update_protection=0', 'jit=disable'] as $i) {
    array_push($ini, '-d', "opcache.$i");
}
$proc = proc_open([PHP_BINARY, '-n', ...$ini, '-t', $doc, '-S', '127.0.0.1:0'],
    [0 => ['pipe', 'r'], 1 => ['file', "$doc/log", 'w'], 2 => ['redirect', 1]], $pipes, $doc, ['PHP_CLI_SERVER_WORKERS' => '3', 'PATH' => getenv('PATH')]);
$addr = null;
for ($i = 0; $i < 100 && $addr === null; $i++) {
    usleep(50000);
    if (preg_match('/Development Server \(http:\/\/(\S+)\) started/', file_get_contents("$doc/log"), $m)) {
        $addr = $m[1];
    }
}
$pids = [];
/** The answers of $n requests sent at once, each from another process. */
function ask(string $script, int $n = 1): array {
    global $addr, $pids;
    $all = [];
    for ($i = 0; $i < $n; $i++) {
        $all[$i] = stream_socket_client("tcp://$addr");
        fwrite($all[$i], "GET /$script.php HTTP/1.0\r\n\r\n");
    }
    $out = [];
    foreach ($all as $fp) {
        $body = explode("\r\n\r\n", stream_get_contents($fp), 2)[1] ?? '- no answer';
        [$pid, $out[]] = explode(' ', trim($body), 2);
        $pids[$pid] = true;
    }
    return $out;
}
/** What every process of the server has for lib.php: the server and its three workers. */
function slow(): void {
    global $pids;
    $pids = $seen = [];
    for ($i = 0; $i < 50 && count($pids) < 4; $i++) {
        $seen += array_flip(ask('slow', 4));
    }
    echo count($pids), ' processes: ', implode(' ', array_keys($seen)), "\n";
}
file_put_contents("$doc/lib.php", '<?php return "one";');
slow();
file_put_contents("$doc/lib.php", '<?php return "two";');
slow();
echo ask('reset')[0], "\n";
slow();
echo 'restarts ', implode(' ', ask('status', 3)), "\n";
file_put_contents("$doc/lib.php", '<?php return "three";');
slow();
echo ask('invalidate')[0], "\n";
slow();
echo 'restarts ', implode(' ', ask('status', 3)), "\n";
$kill = array_keys($pids);
proc_terminate($proc);
proc_close($proc);
foreach ($kill as $pid) {
    @posix_kill((int) $pid, SIGKILL);
}
array_map('unlink', glob("$doc/*"));
rmdir($doc);
