<?php
// A constructor that is a generator sets its promoted properties when it is called.
function strip_dir($s) { return preg_replace("/require\('.*?'\)/", 'require', str_replace(__DIR__ . '/', '', $s)); }
ob_start('strip_dir');
require __DIR__ . '/generator_constructor_promotes.inc';
