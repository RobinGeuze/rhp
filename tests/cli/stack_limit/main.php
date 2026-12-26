<?php
// Runs a script on a small native stack; the sizes in the messages depend on
// the build.
$cmd = 'ulimit -s ' . (int) $argv[2] . '; exec ' . escapeshellarg(PHP_BINARY) . ' -n '
    . escapeshellarg(__DIR__ . '/' . $argv[1]) . ' 2>&1';
exec($cmd, $lines, $status);
echo preg_replace('/\d+ bytes/', 'N bytes', implode("\n", $lines)), "\nstatus $status\n";
