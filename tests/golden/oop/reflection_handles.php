<?php
// The handles that reflection and lazy objects give back, in php's order: a
// call of an internal method frees its arguments, an unused result, then its
// object.
class A {
    public int $p = 1;
    public $o;
    public function __construct(public int|string $z = 5) {}
    function m(int $a, ?A $b = null): ?string { return 'x'; }
    function __destruct() { echo '~', spl_object_id($this), ' '; }
}
#[Attribute]
class At {
    function __construct(public $v = null) {}
    function __destruct() { echo '~At', spl_object_id($this), ' '; }
}
#[At(5)]
class B extends A implements Countable {
    public $hook { get => 1; }
    function count(): int { return 1; }
}
class I {
    function __destruct() { echo '~I', spl_object_id($this), ' '; }
    function __invoke($o) { return new A; }
}
function ids() {
    $o = [];
    for ($i = 0; $i < 6; $i++) $o[] = new stdClass;
    echo '[', implode(',', array_map('spl_object_id', $o)), '] ';
}
function t0() { (new ReflectionClass('A'))->newInstance(...['z' => 3]); }
function t1() { (new ReflectionClass('A'))->newInstance(3); }
function t2() { (new ReflectionClass('A'))->getMethod('m')->getParameters()[1]->getType(); }
function t3() { $r = new ReflectionClass('B'); $r->getAttributes()[0]->newInstance(); }
function t4() { $r = new ReflectionClass('B'); $r->getParentClass()->getConstructor()->getParameters()[0]->getType()->getTypes(); }
function t5() { $r = new ReflectionClass('B'); $r->getInterfaces(); ids(); $r->getProperty('hook')->getHooks(); }
function t6() { $b = new B; $r = new ReflectionClass('B'); $r->getProperty('hook')->getHook(PropertyHookType::Get)->invoke($b); }
function t7() { $r = new ReflectionMethod(new A, 'm'); $r->invoke(new A, 1); $c = $r->getClosure(new A); ids(); $c(1); $r = null; ids(); $c = null; }
function t8() { $r = new ReflectionClass('A'); $o = $r->newLazyProxy(fn($x) => new A); $o->p; $o->o = new At; $o = null; }
function t9() { $r = new ReflectionClass('A'); $o = $r->newLazyProxy(fn($x) => new A); ids(); $o->p; ids(); $o = null; ids(); $r = null; }
function t10() { $r = new ReflectionClass('A'); $o = $r->newLazyGhost([new I, '__invoke']); $o = null; }
function t11() { $r = new ReflectionClass('A'); $o = $r->newLazyProxy(new I); $o->p; ids(); $o = null; }
function t12() { $r = new ReflectionClass('A'); $o = [$r->newLazyProxy(new I), new At]; ids(); $o = null; }
function t13() { (fn() => 1)->call(new A); }
function t14() { (fn() => new A)->call(new A); }
function t15() { (fn($x) => $x)->call(new At, new A); }
function t16() { (fn($x) => $x)->__invoke(new A); }
function t17() { (function() { return [new A, $this]; })->bindTo(new A)->__invoke(); }
function t18() { (function() { return [new A, $this]; })->bindTo(new A); }
function t19() { (new ArrayObject([new A, new At]))->getIterator(); }
function t20() { (new ArrayObject([new A, new At]))->getArrayCopy(); }
for ($i = 0; $i < 21; $i++) { echo $i, ': '; ("t$i")(); ids(); ids(); echo "\n"; }
