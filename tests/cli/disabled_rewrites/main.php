<?php
// printf(), sprintf() and array_map() compile to other instructions, unless
// disable_functions removed them; what they compile to must not need another
// function that may be removed.
function f($x) { return $x + 1; }
if (!function_exists('printf')) {
    eval('function printf($f, ...$a) { echo "[user printf]\n"; return -1; }');
}
include __DIR__ . '/calls.inc';
