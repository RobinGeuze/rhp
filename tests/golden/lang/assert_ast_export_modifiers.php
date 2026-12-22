<?php
// php 8.5.13/8.5.14: modifiers, interface parents, braces and hook
// references kept in assert() messages.
function t(callable $f) { try { $f(); } catch (AssertionError $e) { echo $e->getMessage(), "\n\n"; } }
t(fn() => assert(false && new readonly class(1) extends P implements I, \N\J {
    public function __construct(public readonly int $a, private(set) string $b = 'x', final protected ?int $c = null) {}
}));
t(fn() => assert(false && new class {
    final const A = 1;
    final protected const int B = 2;
    final public $p = 1;
    public private(set) int $q = 3;
    public static ?int $s;
    public $r { &get => $this->r; }
    public $v { final &get { return $this->v; } set(int $x) => $x; }
}));
t(fn() => assert(false && (function () {
    interface A1 extends B1, \C1 { const X = 1; }
    interface A2 { }
    abstract class D1 extends E1 implements A1 { abstract public int $h { get; set; } abstract function f(); }
})));
t(fn() => assert(false && C::{'a' . 'b'} && C::{$x} && C::D && $o::{'k'}));
t(fn() => assert(false && (function () {
    try { } catch (\A | namespace\B | C $e) { }
    new class { use \T, namespace\U; };
})));
