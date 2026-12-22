<?php
// The error log's timestamps: UTC for what is logged before the request
// runs, date.timezone once it does.
$log = sys_get_temp_dir() . '/rhp-startup-log-' . getmypid();
$child = [PHP_BINARY, '-n', '-d', "error_log=$log", '-d', 'log_errors=1', '-d', 'date.timezone=Asia/Tokyo',
    '-d', 'session.gc_divisor=0', '-d', 'openssl.libctx=bogus'];
foreach ([0, 1] as $display) {
    $proc = proc_open([...$child, '-d', "display_errors=$display", '-d', "display_startup_errors=$display",
        '-r', 'echo $undefined, "ran\n";'], [], $pipes);
    var_dump(proc_close($proc));
    echo preg_replace('/^\[\d\d-\w{3}-\d{4} \d\d:\d\d:\d\d /m', '[T ', file_get_contents($log));
    unlink($log);
}
