<?php
// A write past the end of a php://memory stream takes that much memory: past
// memory_limit it is the usual fatal error, and nothing is written.
$m = fopen('php://memory', 'w+');
var_dump(fseek($m, 1000), fwrite($m, 'x'), ftell($m), fstat($m)['size']);
var_dump(fseek($m, PHP_INT_MAX), ftell($m));
$t = fopen('php://temp', 'w+');
var_dump(fseek($t, PHP_INT_MAX), ftell($t)); // (what a write does there is up to the file system)
register_shutdown_function(function () use ($m) {
    $e = error_get_last();
    // (The size is rounded up to the machine's memory pages.)
    echo preg_replace('/allocate \d+/', 'allocate N', $e['message']), "\n";
    var_dump(fstat($m)['size']);
});
ini_set('display_errors', '0');
fwrite($m, 'x');
echo "not reached\n";
