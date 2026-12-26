<?php
// fwrite() to a pipe nobody reads: false, blocking or not; to a full
// non-blocking one: 0.
$write = 'usleep(200000);'
    . ' foreach ([STDOUT, STDOUT, fopen("php://stdout", "w")] as $f)'
    . ' fwrite(STDERR, var_export(fwrite($f, DATA), true) . "\n");';
$block = 'stream_set_blocking(STDOUT, false);';
foreach ([[$write, 1, true], [$block . $write, 1, true], [$block . $write, 10000000, false]] as [$code, $n, $close]) {
    $code = str_replace('DATA', "str_repeat('x', $n)", $code);
    $cmd = [PHP_BINARY, '-n', '-d', 'display_errors=stderr', '-d', 'log_errors=0', '-r', $code];
    $p = proc_open($cmd, [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
    if ($close) {
        fclose($pipes[1]);
    }
    // (how much a pipe holds is the system's)
    echo preg_replace('/^[1-9]\d+$/m', 'some', stream_get_contents($pipes[2]));
    proc_close($p);
}
