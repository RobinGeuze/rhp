<?php
// An error handler that releases the string while its offset is read.
$s = str_repeat('ab', 3);
set_error_handler(function ($n, $m) use (&$s) { echo $m, "\n"; $s = null; return true; });
var_dump($s['1x']);
$s = str_repeat('ab', 3);
var_dump($s[1.7]);
$s = str_repeat('ab', 3);
var_dump($s[$undef]);
$s = str_repeat('ab', 3);
var_dump($s['1x'] ?? 'default');
$s = str_repeat('ab', 3);
var_dump(isset($s[1.7][0]), $s);
