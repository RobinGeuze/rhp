<?php
// One call site that meets different callees, argument counts and types: what
// an earlier pass found out must not be used for a later one.
namespace App;
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));

class P { public function m($x = 'dflt') { return __CLASS__ . ":$x:" . func_num_args(); }
          public static function s() { return static::class; }
          private function priv() { return 'P::priv'; }
          public function callPriv() { return $this->priv(); }
          protected function prot() { return 'P::prot by ' . static::class; } }
class C extends P { public function m($x = 'c', $y = 'y') { return __CLASS__ . ":$x:$y:" . func_num_args(); }
          public function priv() { return 'C::priv'; }
          public function callProt(P $o) { return $o->prot(); } }
class M { public function __call($n, $a) { return "magic $n(" . implode(',', $a) . ')'; }
          public static function __callStatic($n, $a) { return "static magic $n"; } }
class I { public function __invoke($a) { return "invoked $a"; } public function m() { return implode('|', func_get_args()); } }

foreach ([new P, new C, new M, new I, new C, new P] as $o) {
    echo $o->m(), ' ', $o->m(1), "\n";
}
foreach ([new P, new C, new P, new C] as $o) {
    echo $o->callPriv(), ' ', $o::s(), "\n";
}
foreach ([new P, new C, new P] as $o) {
    echo (new C)->callProt($o), "\n";
}
foreach ([P::class, C::class, M::class, C::class] as $c) {
    try { echo $c::s(), ' ', $c::zz(), "\n"; } catch (\Error $e) { echo $e->getMessage(), "\n"; }
}
foreach ([new P, null, 5, new C, 'str', fn() => 1] as $o) {
    try { echo $o->m(), "\n"; } catch (\Error $e) { echo $e->getMessage(), "\n"; }
}

// types: a value that fits, one that is converted, one that is refused
function t(int $i, ?string $s = null, iterable $it = [], C|P|null $p = null) { return var_export($i, true) . '/' . var_export($s, true); }
class S { function __toString() { return 'S!'; } }
foreach ([[1], ['2'], [3, 's'], [4, new S], ['x'], [5.0], [5.5], [null], [6, 7], [7, 'a', [1]], [8, 'a', new \ArrayObject], [9, 'a', 'no'], []] as $args) {
    try {
        echo match (count($args)) { 0 => t(), 1 => t($args[0]), 2 => t($args[0], $args[1]), 3 => t($args[0], $args[1], $args[2]) }, "\n";
    } catch (\Error $e) { echo get_class($e), ': ', preg_replace('/, called in .*/', '', preg_replace('/passed in .* on line/', 'passed on line', $e->getMessage())), "\n"; }
}
function r(int $k): int|string|\Countable { return [1, 's', new \ArrayObject, 2.0, null, [], new P][$k]; }
for ($k = 0; $k < 7; $k++) { try { var_dump(r($k)); } catch (\TypeError $e) { echo $e->getMessage(), "\n"; } }
function v(bool $b): void { if ($b) return; echo "fell off\n"; }
var_dump(v(true), v(false));
function nr(int $a): ?int { if ($a) return $a; }
foreach ([1, 0] as $a) { try { var_dump(nr($a)); } catch (\TypeError $e) { echo $e->getMessage(), "\n"; } }

// an interface type that sees many classes
interface Sh { function n(): string; }
class A1 implements Sh { function n(): string { return 'a1'; } }
class A2 extends A1 { function n(): string { return 'a2'; } }
class B1 implements Sh { function n(): string { return 'b1'; } }
function sh(Sh $s): Sh { return $s; }
foreach ([new A1, new A2, new B1, new A1, new P] as $o) { try { echo sh($o)->n(), "\n"; } catch (\TypeError $e) { echo preg_replace('/, called.*/', '', $e->getMessage()), "\n"; } }

// a function declared after its call site fell back to the global one
function len($s) { return strlen($s); }
for ($i = 0; $i < 3; $i++) {
    echo len('abc'), "\n";
    if ($i == 0) { eval('namespace App; function strlen($s) { return "mine"; }'); }
}
function undefd() { for ($i = 0; $i < 2; $i++) { try { echo later(1), "\n"; } catch (\Error $e) { echo $e->getMessage(), "\n"; eval('namespace App; function later($x) { return "later $x"; }'); } } }
undefd();

// static calls that keep $this and the called class
class Base { function who() { return static::class . '/' . get_class($this); } static function make() { return new static; } static function name() { return static::class; }
  function __construct(public $v = 'v') {} }
class D1 extends Base { function who() { return 'D1>' . parent::who(); } static function name() { return 'D1>' . parent::name() . '>' . self::make()::class; } function __construct() { parent::__construct('d1'); } }
class D2 extends D1 { function who() { return 'D2>' . parent::who() . '>' . Base::who(); } }
foreach ([new D1, new D2, new Base, new D2] as $o) { echo $o->who(), ' ', $o::name(), ' ', $o->v, "\n"; }
foreach ([D1::class, D2::class] as $c) { echo $c::make()->who(), "\n"; }
try { Base::who(); } catch (\Error $e) { echo $e->getMessage(), "\n"; }
$f = function () { return static::name(); };
foreach ([D1::class, D2::class, Base::class] as $c) echo \Closure::bind($f, null, $c)(), "\n";
$g = function () { return $this->priv(); };
foreach ([[new P, P::class], [new C, P::class], [new C, C::class], [new C, null]] as [$o, $s]) {
    echo ($s ? \Closure::bind($g, $o, $s) : \Closure::bind($g, $o))(), "\n";
}

// extra arguments, by-reference parameters and traces
function ex($a) { return implode(',', func_get_args()); }
function trace($a, $b = 2) { $a = 'changed'; return count(debug_backtrace()[0]['args']) . json_encode(debug_backtrace()[0]['args']); }
function &ref(array &$a) { $a[] = count($a); return $a; }
$arr = [];
for ($i = 0; $i < 3; $i++) { echo ex(1), ' ', ex(1, 2, $i), ' ', trace($i), ' ', trace($i, 9), "\n"; $q = &ref($arr); $q[] = 'q'; unset($q); }
echo json_encode($arr), "\n";
