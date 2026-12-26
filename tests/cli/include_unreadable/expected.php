<?php
// A file that is there but may not be read: the warning says so, for an
// include and for auto_append_file.
if (posix_geteuid() === 0) { posix_setuid(65534); }
$f = tempnam(sys_get_temp_dir(), 'unr');
chmod($f, 0);
ob_start();
include $f;
try { require $f; } catch (Error $e) { echo get_class($e), "\n"; }
passthru(escapeshellarg(PHP_BINARY) . ' -n -d include_path=. -d auto_append_file=' . escapeshellarg($f) . ' -r "" 2>&1');
file_put_contents($t = $f . '.php', '<?php echo "script\n";');
passthru(escapeshellarg(PHP_BINARY) . ' -n -d include_path=. -d auto_append_file=' . escapeshellarg($f) . ' ' . escapeshellarg($t) . ' 2>&1');
echo str_replace([realpath($f), $f], 'FILE', ob_get_clean());
unlink($t);
unlink($f);
