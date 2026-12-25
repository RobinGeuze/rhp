<?php
// A generator that has not started stands at its last parameter, a
// constructor's at the last promoted one.
function strip_dir($s) { return preg_replace("/require\('.*?'\)/", 'require', str_replace(__DIR__ . '/', '', $s)); }
ob_start('strip_dir');
require __DIR__ . '/generator_unstarted_line.inc';
