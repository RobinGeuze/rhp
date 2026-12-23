<?php
// unset(), assignment and extract() in code included or evaluated inside a
// function act on the function's own variables, and release them there.
class T { public int $p = 1; }
class D { function __construct(public $n) {} function __destruct() { echo "D$this->n "; } }
function f() { eval('$o = new T; $r = &$o->p; unset($o); $r = "x"; var_dump($r);'); }
f();
function g() {
    $l = 1; $m = new D(1);
    include __DIR__ . '/include_unset.inc';
    echo "after ";
    var_dump(isset($l), isset($m), isset($n), $n);
}
g();
class V { function r($__f) { extract(['m' => new D(2)]); $l = 0; include $__f; echo "end\n"; } }
(new V)->r(__DIR__ . '/include_unset.inc');
function h($a) { eval('unset($a); $b = null;'); echo "x\n"; return 1; }
h(new D(3));
function i() {
    $a = new D(4);
    eval('$a = 1; echo "x\n";');
    eval('$a = new ArrayObject; $w = WeakReference::create($a); unset($a); var_dump($w->get());');
    eval('eval("unset(\$w); \$z = 5;"); var_dump(isset($w));');
    var_dump(isset($w), $z);
}
i();
