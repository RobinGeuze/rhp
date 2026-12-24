<?php
// A stream error under a method of SplFileObject names that method.
set_error_handler(function ($n, $m) { echo "  $n: $m\n"; return true; });
foreach (['fgets', 'fgetc', 'current', 'getCurrentLine', 'fgetcsv', 'fpassthru'] as $m) {
    $o = new SplFileObject('/dev/null', 'w');
    try {
        $o->$m();
    } catch (Exception $e) {
        echo $m, ' ', $e->getMessage(), "\n";
    }
}
$o = new SplFileObject('/dev/null', 'r');
$o->fwrite('abc');
$o->fputcsv(['a'], escape: '');
$o->ftruncate(1);
