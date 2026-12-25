<?php
// A call whose result nobody uses makes no generator: its frame just goes.
function strip_dir($s) { return preg_replace("/require\('.*?'\)/", 'require', str_replace(__DIR__ . '/', '', $s)); }
ob_start('strip_dir');
require __DIR__ . '/generator_unused_result.inc';
