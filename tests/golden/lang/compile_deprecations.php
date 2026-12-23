<?php
// Deprecations php's compiler raises, through the handler; one that throws
// makes the include fail.
set_error_handler(function ($n, $m, $f, $l) { echo str_replace("\0", '\0', preg_replace(['~/\S*/~', '~\$[0-9a-f]+(?=::)~'], ['', '$N'], $m)), " @$l\n"; return true; });
include __DIR__ . '/compile_deprecations.inc';
set_error_handler(function ($n, $m) { throw new Exception($m); });
$file = sys_get_temp_dir() . '/rhp_compile_deprecations_' . getmypid() . '.inc';
file_put_contents($file, '<?php class CD { const namespace = 1; } echo "not reached\n";');
try { include $file; } catch (Exception $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
unlink($file);
