<?php
// Values for a constructor's by-reference parameters, by name.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class V { function __construct(&...$a) { echo json_encode($a), "\n"; } }
class P { function __construct(&$a, $b = 1, &$c = 2) { echo json_encode([$a, $b, $c]), "\n"; } }
foreach ([
    fn () => (new ReflectionClass('V'))->newInstance(x: 2),
    fn () => (new ReflectionClass('V'))->newInstance(1, x: 2),
    fn () => (new ReflectionClass('V'))->newInstanceArgs(['x' => 1, 'y' => 2]),
    fn () => (new ReflectionClass('P'))->newInstance(zz: 1, a: 1),
    fn () => (new ReflectionClass('P'))->newInstance(a: 1, zz: 1),
    fn () => (new ReflectionClass('P'))->newInstance(c: 3, a: 1),
    fn () => (new ReflectionClass('P'))->newInstance(1, a: 1),
    fn () => (new ReflectionClass(new class(...[&$GLOBALS['q']]) { function __construct(&$a) {} }))->newInstance(1),
    fn () => call_user_func([new class { function m(&$a) {} }, 'm'], 1),
    fn () => array_map([new class { function m(&$a) {} }, 'm'], [1]),
] as $f) {
    try { $f(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
// a string names a function, never a method
class A { function m($a) {} static function __callStatic($n, $a) {} }
class B extends A {}
foreach ([fn () => new ReflectionParameter('A::m', 0), fn () => new ReflectionFunction('A::m')] as $f) {
    try { echo $f(), "\n"; } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
}
// the scope of a closure over __callStatic() is the class that has it
var_dump((new ReflectionFunction(B::zz(...)))->getClosureScopeClass()->name);
