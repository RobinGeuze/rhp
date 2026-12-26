<?php
// Closure->__invoke() and Closure->call() are frames of their own in a trace.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class Z {}
$c = function(...$x) { echo (new Exception)->getTraceAsString(), "\n"; debug_print_backtrace(); };
$c->call(new Z, 1); $c->__invoke(1, 2); call_user_func([$c, '__invoke'], 3); call_user_func_array([$c, '__invoke'], [4]); array_map([$c,'__invoke'],[5]);
$c->__invoke(a: 5); $f = [$c,'__invoke']; $f(6); $g = $c->__invoke(...); $g(7); call_user_func([$c,'call'], new Z, 8);
$s = strrev(...); echo $s->__invoke('abc'); try { $s->__invoke([]); } catch (Error $e) { echo $e, "\n"; }
try { $s->__invoke(); } catch (Error $e) { echo $e, "\n"; }
$r = function(&$q){ $q++; }; $v = 1; $r->__invoke($v); echo $v; function gen() { yield 1; } $g2 = gen(...); foreach ($g2->__invoke() as $x) echo $x;
