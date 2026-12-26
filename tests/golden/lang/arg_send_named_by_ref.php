<?php
// Elements, properties and variables by name go by reference to a callee found
// at run time also as named arguments and to C::$m().
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; });
class A { function m(&$a, $b = 0) { $a = ($a ?? 0) + 1; } static function s(&$a, $b = 0) { $a = ($a ?? 0) + 1; }
  function v($a = 0, $b = 0) { return $a; } function __call($n, $a) { var_dump($a); } }
$o = new A; $f = 's'; $m = 'm';
$arr = ['x' => 1]; $p = new stdClass; $p->q = 1; $g = 1; $name = 'g';
$o->m(a: $arr['x']); $o->m(a: $arr['new']); $o->m(b: 2, a: $arr['x']); $o->m(a: $p->q); $o->m(a: $p->new);
$o->m(a: $GLOBALS['g']); $o->m(a: $$name); $o->m(a: $g); $o->m(a: $arr[]);
var_dump($arr, $p, $g);
$o->$m(a: $arr['x']); $o->$m($arr['x']); 
A::$f($arr['x']); A::$f(a: $arr['x']); A::$f($p->q); A::$f($GLOBALS['g']); A::$f($$name); A::$f($g); A::$f(a: $g);
$c = 'A'; $c::$f($arr['x']); $c::s($arr['x']); $c::s(a: $arr['x']); $c::s($GLOBALS['g']); $c::s(a: $GLOBALS['g']); $o::s($arr['x']); $o::$f($arr['x']); $o::$f(a: $arr['y1']);
[$o, 'm']($arr['x']); [$o, 'm'](a: $arr['x']); 'A::s'($arr['x']); (fn(&$a) => $a = 9)(a: $arr['z']);
$cl = function (&$a) { $a = 'cl'; }; $cl(a: $arr['c']); $cl(a: $$name);
var_dump($arr, $p, $g);
var_dump($o->v(a: $arr['none'])); var_dump($o->v(a: $p->none)); var_dump($o->v(a: $GLOBALS['none'])); var_dump(A::$f(b: 1, a: $new['q']['r'])); var_dump($new);
$o->zz(a: $arr['none']);
try { $o->m(zz: $arr['bad']); } catch (Error $e) { echo $e->getMessage(), "\n"; } var_dump(isset($arr['bad']));
new class($arr['ct']) { function __construct(&$a) { $a = 'ct'; } }; $k = 'K'; class K { function __construct(&$a) { $a = 'k'; } } new $k(a: $arr['kk']); new $k($arr['k2']); new K(a: $arr['k3']); var_dump($arr);
