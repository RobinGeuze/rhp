<?php
// The wrapper, code and terminating flag of errors under nested URLs.
class W
{
    public $context;
    function stream_open($p, $m, $o, &$x) { return false; }
}
set_error_handler(fn($n, $m) => print("  $n: $m\n"));
stream_wrapper_register('uok', 'W');
$ctx = stream_context_create(['stream' => [
    'error_mode' => StreamErrorMode::Silent,
    'error_handler' => function (array $errors) {
        foreach ($errors as $e) {
            echo '  ', $e->wrapperName, ' ', $e->code->name, ' ', var_export($e->terminating, true), ' ', $e->message, "\n";
        }
    },
]]);
$urls = ['uok://x', 'zzz://x', 'file://host/x'];
foreach (['', 'compress.zlib://', 'compress.bzip2://', 'php://filter/resource='] as $outer) {
    foreach ($urls as $u) {
        foreach (['r', 'w'] as $mode) {
            echo $mode, ' ', $outer, $u, "\n";
            $f = fopen($outer . $u, $mode, false, $ctx);
            if ($f) {
                echo "  opened\n";
                fclose($f);
            }
        }
    }
}
