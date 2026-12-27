<?php
// Which Closure objects share the static closures declared in their body:
// those made in the scope of the first one. A closure rebound to another
// scope has its own, and so does each alias of a trait method.
class P {}
class Q extends P {}
$z = static function () { return static fn() => static::class; };
$z1 = $z->bindTo(null, P::class);
$z2 = $z->bindTo(null, P::class);
$z3 = $z->bindTo(null, Q::class);
var_dump($z1() === $z1(), $z2() === $z2(), $z1() === $z2(), $z3() === $z3(), $z() === $z());
echo $z1()(), $z2()(), $z3()(), "\n";
$c = clone $z1;
var_dump($c() === $c(), $c() === $z1());
// Back in the first scope, still its own.
$back = $z1->bindTo(null, null);
var_dump($back() === $back(), $back() === $z());

$y = function () { return static fn() => static::class; };
$y1 = $y->bindTo(new P, P::class);
$y2 = $y->bindTo(new Q, P::class);
$y1(); $y2();
var_dump($y1() === $y1(), $y2() === $y2(), $y1() === $y2(), $y->call(new P) === $y->call(new P));
echo $y1()(), $y2()(), "\n";

class R { function mk() { return function () { return static fn() => static::class; }; } }
class S extends R {}
$a = (new R)->mk();
$b = (new S)->mk();
$c = (new R)->mk();
var_dump($a() === $b(), $a() === $a(), $a() === $c());

class Macros {
    static $m = [];
    static function macro($n, $f) { static::$m[$n] = $f; }
    function __call($n, $a) { return static::$m[$n]->bindTo($this, static::class)(...$a); }
}
class MoreMacros extends Macros {}
Macros::macro('x', function () { return static fn() => static::class; });
$s = new SplObjectStorage;
for ($i = 0; $i < 4; $i++) {
    foreach ([new Macros, new MoreMacros] as $o) {
        $s[$f = $o->x()] = 1;
        echo $f(), ' ';
    }
}
var_dump(count($s));

trait T {
    static function a() { return static fn() => [self::class, static::class]; }
    static function outer() { return function () { return static fn() => 1; }; }
}
class A { use T { a as b; outer as outer2; } }
class B extends A {}
class D extends A { use T; }
var_dump(A::a() === A::a(), A::b() === A::b(), A::a() === A::b());
var_dump(B::b() === B::b(), D::a() === D::a(), D::a() === D::b());
var_dump(A::outer()() === A::outer2()());
