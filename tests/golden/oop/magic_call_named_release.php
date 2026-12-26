<?php
// The named arguments of a __call are held by its frame too: they go after
// its variables, the others with them. Without others the frame shares the array.
class D { public $n; function __construct($n) { $this->n = $n; } function __destruct() { echo "~{$this->n}#", spl_object_id($this), ' '; } }
class M {
    function __call($n, $a) { $l = new D('l'); echo $n, count($a), count(func_get_args()), ' '; }
    static function __callStatic($n, $a) { $l = new D('l'); return $a['a'] ?? null; }
}
class G { function __call($n, $a) { yield $a; } }
function next_id() { echo '| ', spl_object_id(new stdClass), "\n"; }
function a() { (new M)->zz(new D('b'), a: new D('a')); next_id(); } a();
function b() { (new M)->zz(b: new D('b'), a: new D('a')); next_id(); } b();
function c() { M::zz(new D('b'), a: new D('a')); next_id(); } c();
function d() { M::zz(b: new D('b'), a: new D('a')); next_id(); } d();
function e() { $r = M::zz(new D('b'), a: new D('a')); echo 'k '; $r = null; next_id(); } e();
function f() { $x = [new D('p'), 'q' => new D('q')]; (new M)->zz(...$x); echo 'k '; $x = null; next_id(); } f();
function g() { foreach ((new G)->zz(new D('b'), a: new D('a')) as $v) { echo count($v), ' '; } $v = null; next_id(); } g();
