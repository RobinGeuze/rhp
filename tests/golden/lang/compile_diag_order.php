<?php
// Compile diagnostics come in the order php compiles in, also on one line.
set_error_handler(function ($n, $m, $f, $l) { echo "$l $m\n"; });
eval('class Foo { function __construct(){ return 5; } function __debugInfo():?array { return null; } }');
eval('class Foo2 {
 function __construct(){ return 5; }
 function __debugInfo():?array { return null; } }');
eval('namespace let; class is { const namespace = 1; function __destruct(){ try { return; } finally { return; } } }');
