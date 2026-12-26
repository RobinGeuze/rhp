<?php
class X { function __construct(public $n){} function __destruct(){ echo "d{$this->n}\n"; } }
function f(...$r){ $r[0]=null; echo "in\n"; }
f(new X(1)); echo "after\n";
function g(...$r){ $r=null; echo "in\n"; }
g(new X(2)); echo "after\n";
function h($a,...$r){ $r[0]=null; echo "in\n"; }
h(1,new X(3), new X(4)); echo "after\n";
function i(...$r){ unset($r[0]); echo "in\n"; }
i(new X(5)); echo "after\n";
i(...[new X(6)]); echo "after\n";
function j(){ echo "in\n"; } j(new X(7)); echo "after\n";
function k($a){ $a=null; echo "in\n"; } k(new X(8)); echo "after\n";
function l(...$r){ $r=[]; echo "in\n"; return 1; } l(a: new X(9)); echo "after\n";
call_user_func('f', new X(10)); echo "after\n";
call_user_func_array('f', [new X(11)]); echo "after\n";
(new class { function m(...$r){ $r[0]=null; echo "in\n"; } })->m(new X(12)); echo "after\n";
function gen(...$r){ $r[0]=null; echo "in\n"; yield 1; } foreach(gen(new X(13)) as $_); echo "after\n";
$c = function(...$r){ $r[0]=null; echo "in\n"; }; $c(new X(14)); echo "after\n";
function va(...$r){ func_get_args(); $r[0]=null; echo "in\n"; } va(new X(15)); echo "after\n";
new class(new X(16)) { function __construct(...$r){ $r[0]=null; echo "in\n"; } }; echo "after\n";
