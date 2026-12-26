<?php
// Variables sent to callees known only at run time, by value and by reference.
class A
{
    function v($a, $b = 2) { var_dump($a); }
    function r(&$x, $y) { $x = $y; }
    function __call($n, $a) { var_dump($n, $a); }
    static function s(&$q) { $q[] = 1; }
}
function f()
{
    $o = new A;
    $o->v($u);
    $o->r($n, 5);
    var_dump($n);
    $k = 3;
    $o->r($k, $k);
    var_dump($k);
    $o->zz($undef, $k);
    A::s($arr);
    A::s($arr);
    var_dump($arr);
    $z = [1];
    $o->v($z);
    $z[] = 2;
    var_dump($z);
}
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
f();
$o = new A;
$o->r($glob, $glob2);
var_dump($glob);
$o->v($glob2);
