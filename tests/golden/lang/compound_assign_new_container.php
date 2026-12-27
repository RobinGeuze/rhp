<?php
// Compound assignments and ++ below a container that is not there yet:
// the diagnostics, and what a throwing error handler leaves behind.
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
$a = false; $a['x'] .= 1; var_dump($a);
$a = false; $a['x']['y'] .= 1; var_dump($a);
$a = false; $a[] .= 1; var_dump($a);
$a = false; $a['x']++; var_dump($a);
$b = [false]; $b[0]['x'] .= 1; var_dump($b);
$o = new stdClass; $o->p = false; $o->p['x'] .= 1; var_dump($o);
restore_error_handler();
set_error_handler(function ($n, $m) { throw new ErrorException($m); });
function t($f) {
    try { $f(); }
    catch (Throwable $e) { do { echo get_class($e), ': ', $e->getMessage(), "\n"; } while ($e = $e->getPrevious()); }
}
t(function () { try { $a['x'] .= 1; } finally { var_dump($a); } });
t(function () { try { $a['x']['y'] .= 1; } finally { var_dump($a); } });
t(function () { try { $a['x']++; } finally { var_dump($a); } });
t(function () { $a = false; try { $a['x'] .= 1; } finally { var_dump($a); } });
t(function () { $u->p .= 1; });
t(function () { $u->p++; });
t(function () { $u->p['x'] .= 1; });
// The name docref gives a function that a builtin calls back.
restore_error_handler();
ini_set('intl.use_exceptions', 0);
$r = new ResourceBundle('en', null);
function g($r) { return $r['nope']; }
array_map('g', [$r]);
echo intl_get_error_message(), "\n";
