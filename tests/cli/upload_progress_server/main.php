<?php
// session.upload_progress with the built-in server: what the session holds
// after an upload, one cancelled by the session, and an id that is refused.
$dir = sys_get_temp_dir() . '/rhp-upload-progress-' . getmypid();
mkdir($dir);
function run(string $title, array $ini, array $requests): void
{
    global $dir;
    echo "=== $title\n";
    $log = "$dir/log";
    $cmd = [PHP_BINARY, '-n', '-d', 'log_errors=0', '-d', "session.save_path=$dir", '-d', 'session.gc_probability=0',
        '-d', 'session.upload_progress.enabled=1', '-d', 'session.upload_progress.prefix=progress_', '-d', 'session.upload_progress.name=UP'];
    foreach ($ini as $k => $v) {
        array_push($cmd, '-d', "$k=$v");
    }
    array_push($cmd, '-t', __DIR__ . '/doc', '-S', '127.0.0.1:0');
    $proc = proc_open($cmd, [['pipe', 'r'], ['file', $log, 'w'], ['redirect', 1]], $pipes);
    $addr = null;
    for ($i = 0; $i < 100 && $addr === null; $i++) {
        usleep(50000);
        if (preg_match('/Development Server \(http:\/\/(\S+)\) started/', file_get_contents($log), $m)) {
            $addr = $m[1];
        }
    }
    foreach ($requests as [$uri, $id, $parts]) {
        $body = '';
        foreach ($parts as [$name, $file, $data]) {
            $body .= "--XX\r\nContent-Disposition: form-data; name=\"$name\"" . ($file === null ? '' : "; filename=\"$file\"") . "\r\n\r\n$data\r\n";
        }
        $body .= "--XX--\r\n";
        $fp = stream_socket_client("tcp://$addr");
        fwrite($fp, "POST $uri HTTP/1.0\r\n" . ($id === null ? '' : "Cookie: PHPSESSID=$id\r\n")
            . "Content-Type: multipart/form-data; boundary=XX\r\nContent-Length: " . strlen($body) . "\r\n\r\n$body");
        $r = stream_get_contents($fp);
        fclose($fp);
        [$head, $out] = explode("\r\n\r\n", $r, 2) + [1 => ''];
        echo "--- $uri, ", preg_match_all('/^Set-Cookie: PHPSESSID=[^;]+; path=\//m', str_replace("\r", '', $head)), " cookie(s)\n", str_replace(__DIR__, 'DIR', $out);
    }
    usleep(200000);
    proc_terminate($proc);
    proc_close($proc);
    echo '--- log ', preg_replace(['/^\[[^]]+\]/m', '/127\.0\.0\.1:\d+/'], ['[T]', 'ADDR'], strstr(str_replace(__DIR__, 'DIR', file_get_contents($log)), "started\n")), "\n";
}
$field = ['UP', null, 'k'];
$big = str_repeat('0123456789', 3000);
$any = ['session.use_strict_mode' => 0];
$keep = $any + ['session.upload_progress.cleanup' => 0, 'session.upload_progress.freq' => 0, 'session.upload_progress.min_freq' => 0];
run('kept', $keep, [
    ['/up.php', 'one', [['before', 'b.txt', 'x'], $field, ['a', 'a.txt', 'abc'], ['b[]', 'big.txt', $big], ['c', '', '']]],
    ['/up.php?cancel=1', 'two', [['v', null, 'w']]],
    ['/up.php', 'two', [$field, ['a', 'a.txt', $big], ['b', 'b.txt', $big], ['last', null, '1']]],
    ['/up.php', null, [$field, ['a', 'a.txt', 'abc']]],
]);
run('cleaned up', $any + ['session.upload_progress.freq' => 0, 'session.upload_progress.min_freq' => 0], [
    ['/up.php', 'one', [$field, ['a', 'a.txt', 'abc']]],
]);
run('seldom', $any + ['session.upload_progress.cleanup' => 0, 'session.upload_progress.min_freq' => 100], [
    ['/up.php', 'three', [$field, ['a', 'a.txt', $big], ['b', 'b.txt', $big]]],
]);
run('strict ids', ['session.use_strict_mode' => 1] + $keep, [
    ['/up.php', 'unknown', [$field, ['a', 'a.txt', 'abc']]],
    ['/anon.php', null, []],
]);
run('numeric key', $keep + ['session.upload_progress.prefix' => ''], [
    ['/up.php', 'four', [['UP', null, '12'], ['a', 'a.txt', 'abc']]],
]);
array_map('unlink', glob("$dir/*"));
rmdir($dir);
