<?php
// php 8.6 deprecates a return in a finally block: the compiler's notices
// come first, then the output of the code itself.
set_error_handler(function ($n, $m, $f, $l) { echo "[$m] ", basename($f), ":$l\n"; return true; });
include __DIR__ . '/generator_lifecycle_edges.inc';
