<?php
// copy() from and to file:// with a host.
set_error_handler(fn($n, $m) => print("  $n: $m\n"));
var_dump(copy('file://host/x', '/nonexistent/y'), copy('/dev/null', 'file://host/x'), copy('file://host/x', 'file://host/y'));
