<?php
// The value of each part of a `for` that is not its test goes at once.
class D { static $o; public $n; function __construct($n) { $this->n = $n; } function __destruct() { echo "~$this->n\n"; } }
function d($n) { return new D($n); }
for (D::$o = new D('static'); isset(D::$o);) { D::$o = null; echo "in\n"; }
for ($o = new D('var'); $o;) { $o = null; echo "in\n"; }
for ($a = $b = new D('two'); $a; $a = null) { $b = null; $a = $a->n; echo "in\n"; }
for (new D('init'), $i = 0; $i < 2; d("step$i"), $i++) { echo "in\n"; }
for ($i = 0; $i < 2; $i++, $x = [new D("elem$i")]) { $x = null; echo "in\n"; }
for ($i = 0; d("test$i"), $i < 2; $i++) { echo "in\n"; }
function f() {
    for ($q ??= new D('local'); $q;) { $q = null; echo "in\n"; }
    for ($c = clone new D('clone'), $i = 0; $i < 1; $i++) { $c = null; echo "in\n"; }
}
f();
echo "end\n";
