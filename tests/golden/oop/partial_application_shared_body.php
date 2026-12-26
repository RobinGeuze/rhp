<?php
// One place that applies the methods of several classes: a body per function,
// evaluated in the class of the closure.
trait T {
    public static function show($y = self::K, $w = self::class, $z = new self) { return [$y, $w, get_class($z), static::class]; }
    private $c = 0;
    function count($a = null) { static $n = 0; return ++$n; }
    function own(self $x) { return $x::class; }
}
class A { const K = 'AK'; use T; }
class B { const K = 'BK'; use T; }
function show($c) { return $c::show(w: ?, ...)(3); }
foreach (['A', 'B', 'A', 'B'] as $c) echo json_encode(show($c)), "\n";
function count_up($c) { return $c->count(?)(1); }
foreach ([new A, new B, new A] as $c) echo count_up($c), " ";
echo "\n";
function own($c, $v) { return $c->own(?)($v); }
foreach ([[new A, new A], [new B, new B], [new B, new A], [new A, new B]] as [$c, $v]) {
    try { echo own($c, $v), "\n"; } catch (TypeError $e) { echo preg_replace('~\{.*\}|, called.*~', '', $e->getMessage()), "\n"; }
}
$f = static function ($x, $y = self::K) { return "$x $y"; };
function call($c) { return $c(?, ...)(1); }
foreach (['A', 'B', 'A'] as $c) echo call($f->bindTo(null, $c)), "\n";

// self and parent in the types are what the compiler made of them.
class P {}
class C extends P { function m(self|int $q, ?self $r, parent $p, self $s): ?self {} }
trait U { function m(self $q, ?self $r): self { return $this; } }
class D { use U; }
$anon = new class extends P { function m(self $q, parent $r): ?parent {} };
$cl = (function (self $q, ?self $r): self {})->bindTo(null, 'C');
foreach ([(new C)->m(?, ?, ?, ?), (new D)->m(?, ?), $anon->m(?, ?), $cl(?, ?)] as $f) {
    $r = new ReflectionFunction($f);
    foreach ($r->getParameters() as $p) echo $p->getType(), ' ';
    echo ': ', $r->getReturnType(), "\n";
}
