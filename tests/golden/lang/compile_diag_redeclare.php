<?php
// Compiling a file stops at a function declared before: only the
// diagnostics up to there show.
ob_start(fn($o) => str_replace(__DIR__ . '/', '', $o));
set_error_handler(function ($n, $m) { echo "H $m\n"; });
function a1() {}
include __DIR__ . '/compile_diag_redeclare.inc';
