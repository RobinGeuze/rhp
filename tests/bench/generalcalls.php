<?php
// Calls that have no direct form (crates/rhp-vm/src/direct.rs) or that need
// something the direct path leaves to the general one: surplus, named,
// variadic and by-reference arguments, a conversion, a return through a
// finally, a generator. And a store that meets six classes in turn.
class A { public $p = 0; }
class B extends A {}
class C extends A {}
class D extends A {}
class E extends A {}
class F extends A {}
function one($a) { return $a; }
function two($a, $b = 2) { return $b; }
function any(...$a) { return $a[0]; }
function ref(&$a) { $a++; }
function real(float $a): float { return $a; }
function text(string $a): string { return $a; }
function widened(): float { return 1; }
function last($a) { try { return $a; } finally { $a = 2; } }
function gen() { yield 1; yield 2; }
function run(int $n): float {
    $l = [new A, new B, new C, new D, new E, new F];
    $t = 0.0;
    $r = 0;
    for ($i = 0; $i < $n; $i++) {
        $t += one($i, 2, 3) + two(b: 1, a: $i) + any($i, 2) + last($i);
        ref($r);
        $t += real($i) + widened() + (int) text($i);
        foreach (gen() as $v) { $t += $v; }
        $l[$i % 6]->p = $i;
    }
    return $t + $r;
}
echo run(100000), "\n";
