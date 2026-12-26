<?php
// The parameters of a generator are done when it is called: defaults are
// evaluated then, and what they throw comes from the call.
function strip_dir($s) { return preg_replace("/require\('.*?'\)/", 'require', str_replace(__DIR__ . '/', '', $s)); }
ob_start('strip_dir');
require __DIR__ . '/generator_parameters_first.inc';
