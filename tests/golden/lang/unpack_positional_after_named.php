<?php
// A positional element after a named one ends the unpacking at once.
function f($a = 0, &$b = 1, $c = 2) { return [$a, $b, $c]; }
function g() { echo "1\n"; yield 'b' => 1; echo "2\n"; yield 5; echo "never\n"; yield 6; }
set_error_handler(function ($n, $m) { echo $m, "\n"; return true; });
foreach ([fn() => f(...g()), fn() => (fn(...$x) => $x)(...g())] as $c) {
    try { $c(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
