<?php
// $x op= $y reads $y first, $x = $x op $y reads $x first.
function f() { $a -= $b; }
function g() { $a = $a - $b; }
function h() { $a = $a . $b; }
function i() { $a .= $b; }
set_error_handler(function ($n, $m) { echo "$m\n"; });
f(); echo "\n"; g(); echo "\n"; h(); echo "\n"; i();
