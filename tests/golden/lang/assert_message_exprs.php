<?php
// The expression in an assert() message and in a printed default value.
namespace Q;
enum U { case A; }
$t = [
 fn() => assert(false && "a$b[0] ${c} {$d->e}f $g->h {$i['k']} $j[k] \$ $l"),
 fn() => assert(false && `ls $x`),
 fn() => assert(false && $o::$n && $o::{'a b'} && ${'a b'} && ${'ab'} && ${'q\'s\\'} && $o->{'x y'} && $o->{'x'} && $o->{1} && $o::$n() && $o->$n() && $o::{$n . 'x'}()),
 fn() => assert(false && ($a ?? 'B')::f() && ($a->b)::$c && ($a . 'x')::D && ($a->b)::class && new ($a . 'x')(1) && $a instanceof ($b . 'c') && ($a->f)() && $a->f() && $a['x']() && f()() && 'str'() && 'A::b'() && [1, 2]() && (fn() => 1)() && new $a->b(1) && new $a['x'] && new ('a') && new static),
 fn() => assert(false && [1e15, 1e100, 1e22, 0.1, 1e14, 123456789.123456789, -0.0, 1.5e-7, INF, 2.0, 1_000.5]),
 fn() => assert(false && f(...) && A::m(...) && $a::m(...) && ($a->b)(...) && $a->m(...) && ($a->b)::m(...)),
 fn() => assert(false && new class { public $p { get => 1; set(int|string $v) { $this->p = $v; } } abstract function x(); }),
 fn() => assert(false && new class extends D { public $p { #[X] get { return parent::$p::get(); } set { (parent::$p)::set($value); parent::$p::set($value); } } }),
 fn() => assert(false && printf("a%s", 1) && array_map(f(...), [1]) && <<<X
   a $b
   {$c}
   X),
 fn() => assert(false && "$a{$b}c$d" && "{$a[1]}$b->c[0]" && "\t$x\n" && $a?->{'b c'}?->d),
 fn() => assert(false && static::$a && self::${'x y'} && static::A && self::{'B'} && $x::{'class'} && U::A->name),
 fn() => assert(false && $f |> strlen(...) |> (fn($x) => $x) |> $g),
];
foreach ($t as $f) try { $f(); } catch (\Throwable $e) { echo $e->getMessage(), "\n"; }
class R { const F = 0.1; function f($a = 1e100, $b = R::F . 'x', $c = new \stdClass(1.0), $d = PHP_INT_MAX . "a$", $e = strlen(...), $f = [1.5, 'a' => \Q\X::{'y z'}]) {} }
foreach ((new \ReflectionMethod('Q\R', 'f'))->getParameters() as $p) echo $p, "\n";
