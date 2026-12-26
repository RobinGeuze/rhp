<?php
// A static closure without captures or static variables, and a first-class
// callable of a named function, are one object per site; the called scope
// keeps apart what `static` means.
function s() { return static fn() => 1; }
function f() { return static function () { return 2; }; }
function withStatic() { return static function () { static $n = 0; return ++$n; }; }
function captures($x) { return static fn() => $x; }
function nonStatic() { return function () {}; }
var_dump(s() === s(), f() === f(), withStatic() === withStatic(), captures(1) === captures(1), nonStatic() === nonStatic());
var_dump(strlen(...) === strlen(...), \strlen(...) === strlen(...), s(...) === s(...));

$seen = [];
for ($i = 0; $i < 3; $i++) {
    $seen[] = static fn() => $i;
}
var_dump($seen[0] === $seen[1]);

trait T {
    public static function name() { return (static fn() => static::class)(); }
    public static function make() { return static fn() => [self::class, static::class]; }
    public static function nested() { return static fn() => static fn() => static::class; }
    public static function fcc() { return self::name(...); }
}
class A { use T; }
class B extends A {}
class C { use T; }
foreach (['A', 'B', 'C', 'A', 'B', 'C'] as $c) {
    echo $c::name(), ' ', implode(',', $c::make()()), ' ', $c::nested()()(), ' ', $c::fcc()(), "\n";
}
var_dump(A::make() === A::make(), A::make() === C::make(), A::name(...) === A::name(...));

class Model {
    public static array $boot = [];
    public static function boot() { static::$boot[static::class] = static fn() => static::class; }
}
class User extends Model {}
class Post extends Model {}
User::boot(); Post::boot(); Model::boot(); User::boot();
foreach (Model::$boot as $k => $f) {
    echo $k, ' ', $f(), "\n";
}

function dflt($f = static function () { return 3; }) { return $f; }
var_dump(dflt()(), dflt() === dflt());
function gen() { yield static fn() => 1; yield static fn() => 1; }
[$a, $b] = iterator_to_array(gen());
var_dump($a === $b);
$bound = Closure::bind(s(), null, A::class);
var_dump($bound === s(), (new ReflectionFunction(s()))->getClosureScopeClass());
