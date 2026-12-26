<?php
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
// $GLOBALS[...] as an argument of a call whose callee is known only at run time.
class A {
    public $p = 5;
    public array $q = [];
    function __construct(&$c = null) { $c = 'ctor'; }
    function m(&$a) { $a = 1; }
    function w($a) { var_dump($a); }
    function r(&...$a) { foreach ($a as $k => &$v) $v = "v$k"; }
    static function s(&$a) { $a = 3; }
    function __invoke(&$a) { $a = 4; }
    function two(&$a, $b) { $a .= $b; }
}
function test(A $o) {
    $o->m($GLOBALS['g1']);
    $o->r($GLOBALS['g2'], $GLOBALS['g3']['x'][], $GLOBALS['g3']['y']);
    A::s($GLOBALS['g4']);
    $c = 'A';
    $c::s($GLOBALS['g5']);
    $f = 'm';
    $o->$f($GLOBALS['g6']);
    $o($GLOBALS['g7']);
    $n = 'g8';
    $o->m($GLOBALS[$n]);
    $o->m(...[1 => 1], ...[]);
}
try { test(new A); } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump($g1, $g2, $g3, $g4, $g5, $g6, $g7, $g8);
$o = new A($GLOBALS['g9']);
var_dump($g9);
$g12 = $o;
$o->m($GLOBALS['g12']->p);
$o->m($GLOBALS['g12']->q['k']);
var_dump($o);
$o->two($GLOBALS['g13'], $GLOBALS['g13'] = 'x');
var_dump($g13);
// By value: read, with its warning.
$o->w($GLOBALS['g1']);
$o->w($GLOBALS['none']);
$o->w($GLOBALS['none2']['x']);
$o->w($GLOBALS['none3']->x);
var_dump(isset($none), isset($none2), isset($none3));
