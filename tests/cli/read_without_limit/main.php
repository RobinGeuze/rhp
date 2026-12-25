<?php
// Every read without a limit of its own stops at memory_limit. How much is
// asked for then depends on php's file system reads; not for str_split().
foreach ([
    'file_get_contents("/dev/zero");',
    'stream_get_contents(fopen("/dev/zero", "r"));',
    'file("/dev/zero");',
    'fgets(fopen("/dev/zero", "r"));',
    '$m = fopen("php://memory", "w+"); stream_copy_to_stream(fopen("/dev/zero", "r"), $m);',
    'file_get_contents("php://filter/read=string.rot13/resource=/dev/zero");',
    '$s = str_repeat("a", 3000000); str_split($s);',
] as $code) {
    $p = proc_open([PHP_BINARY, '-n', '-d', 'memory_limit=32M', '-d', 'log_errors=0', '-r', $code], [1 => ['pipe', 'w'], 2 => ['redirect', 1]], $pipes);
    $out = stream_get_contents($pipes[1]);
    if (!str_contains($code, 'str_split')) {
        $out = preg_replace('/allocate \d+/', 'allocate N', $out);
    }
    echo "== $code\n", $out, proc_close($p), "\n";
}
