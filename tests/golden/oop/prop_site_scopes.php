<?php
// One property read or write instruction meets objects of many classes, and
// runs in many scopes: what it found for one must not serve another.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class A {
    private $p = 'A private';
    static function get($o) { return $o->p; }
    static function set($o, $v) { $o->p = $v; }
    static function has($o) { return $o->p ?? 'none'; }
}
class B extends A { public $p = 'B public'; }
class C extends B { public $p = 'C public'; public $q = 1; }
class D { public $x, $y, $z; public $p = 'D public'; }
class M { public $a = 1; function __get($n) { return "M::__get($n)"; } function __isset($n) { echo "[isset $n]"; return true; }
    function __set($n, $v) { echo "[set $n]"; } }
class H { public $p = 'H' { get => $this->p . ' hooked'; set { echo "[hook set]"; $this->p = $value; } } }
class R { private $p = 'R private'; }

$list = [new A, new B, new A, new C, new D, (object) ['p' => 'dynamic'], new M, new H, new B, new R, new A];
for ($round = 0; $round < 3; $round++) {
    foreach ($list as $i => $o) {
        try { echo get_class($o), ': ', A::get($o), ' | ', A::has($o); } catch (Error $e) { echo $e->getMessage(); }
        try { A::set($o, "w$round$i"); echo ' -> ', A::get($o); } catch (Error $e) { echo ' ', $e->getMessage(); }
        echo "\n";
    }
}
// The private and the public one of a B are two properties.
$b = new B;
A::set($b, 'private one');
$b->p = 'public one';
var_dump($b, A::get($b), $b->p);

// The same body with other scopes: a trait, and a closure bound around.
trait T {
    function rd($o) { return $o->s; }
    function wr($o, $v) { $o->s = $v; }
}
class T1 { use T; private $s = 'T1'; }
class T2 { use T; protected $s = 'T2'; }
class T3 extends T2 { public $s = 'T3'; }
$os = [new T1, new T2, new T3];
for ($r = 0; $r < 2; $r++) {
    foreach ($os as $x) {
        foreach ($os as $y) {
            try { $x->wr($y, $x::class . " wrote $r"); echo $x->rd($y), "\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; }
        }
    }
}
$read = function ($o) { return $o->s; };
$write = function ($o, $v) { $o->s = $v; $o->s .= '!'; return $o->s; };
foreach ([T1::class, T2::class, null, T3::class, T1::class] as $scope) {
    $r = $scope ? Closure::bind($read, null, $scope) : $read;
    $w = $scope ? Closure::bind($write, null, $scope) : $write;
    foreach ($os as $o) {
        try { echo $scope ?? 'none', ' reads ', $r($o), "\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; }
        try { echo $scope ?? 'none', ' writes ', $w($o, 'v'), "\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    }
}

// Not objects at the same instruction.
function plain($o) { return $o->p; }
foreach ([new D, null, 5, 'str', [], new D, fn () => 1] as $o) {
    try { var_dump(plain($o)); } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
