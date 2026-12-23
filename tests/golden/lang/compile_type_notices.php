<?php
// The notices of a type name: once per property or constant, again for a
// hook's own type and for a promoted parameter's property.
set_error_handler(function ($n, $m, $f, $l) { echo "$m @$l\n"; return true; });
include __DIR__ . '/compile_type_notices.inc';
echo "loaded\n";
