<?php
// foreach by reference: what the loop variable and the loop's hold on its
// array let go is destructed there, in global scope and in a function.
class D {
    public $p;
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
}
// Statements that ask for no destructor check of their own.
function idle($x) { return $x; }

echo "-- elements unset in the loop\n";
$b = [new D(1), new D(2), new D(3)];
foreach ($b as $k => &$v) { echo "body $k\n"; unset($b[$k]); }
echo "end\n";
unset($v);
echo "after\n";

echo "-- elements assigned and unset in the loop\n";
$b = [0, 1, 2];
foreach ($b as $k => &$w) { $w = new D("w$k"); unset($b[$k]); echo "body $k\n"; }
echo "end\n";
$w = null;
echo "after\n";

echo "-- in a function\n";
function f() {
    $b = [new D(4), new D(5)];
    foreach ($b as $k => &$v) { echo "body $k\n"; unset($b[$k]); }
    echo "end\n";
}
f();
echo "after\n";

echo "-- the object goes in the loop, break\n";
function g() {
    $o = new stdClass;
    $o->a = [1, new D(6)];
    foreach ($o->a as &$v) { $o = null; break; }
    echo "1\n"; echo "2\n";
}
g();
echo "3\n";

echo "-- the object goes in the loop, to its end\n";
function h() {
    $o = new stdClass;
    $o->a = [1, new D(7)];
    foreach ($o->a as $k => &$v) { $o = null; echo "body $k\n"; }
    echo "1\n";
    $v = 0;
    echo "2\n";
}
h();
echo "3\n";

echo "-- the variable is bound elsewhere in the loop\n";
function i() {
    $a = [1, new D(8)];
    $c = [];
    foreach ($a as &$v) { $a = &$c; break; }
    echo "1\n"; echo "2\n";
}
i();
echo "3\n";

echo "-- return out of the loop\n";
function j() {
    $o = new stdClass;
    $o->a = [1, new D(9)];
    foreach ($o->a as &$v) { $o = null; return idle("returned\n"); }
}
echo j();
echo "3\n";

echo "-- a property of each element's object\n";
$l = [new D(10), new D(11)];
foreach ($l as &$x) { $x->p = new D("p$x->n"); $x = 1; echo "body\n"; }
unset($x);
echo "done\n";
