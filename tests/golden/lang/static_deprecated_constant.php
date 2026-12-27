<?php
// A deprecated class constant is not folded: the static's initializer reports it.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class A {
    #[\Deprecated('no')] const D = 1;
    const E = self::D + 1;
    const F = 5;
    static function f() { static $x = self::D; static $y = A::D; static $z = self::F; return [$x, $y, $z]; }
    static function g() { static $x = self::E; return $x; }
}
echo json_encode(A::f()), json_encode(A::f()), "\n";
echo A::g(), A::g(), "\n";
