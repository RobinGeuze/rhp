<?php
// When what was sent is released.
class D { function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; } }
class A
{
    function v($a, $b = null) { echo "in\n"; $a = null; echo "out\n"; }
    function r(&$a, $b = null) { echo "in\n"; $a = null; echo "out\n"; }
    function boom() { throw new Exception('boom'); }
    static function s($a) { echo "s\n"; }
}
function by_value() { $o = new A; $d = new D('value'); $o->v($d); echo "back\n"; $d = null; echo "end\n"; }
function by_ref() { $o = new A; $d = new D('ref'); $o->r($d); echo "back\n"; }
function dropped() { $o = new A; $d = new D('dropped'); $o->v($d, $d = null); echo "back\n"; }
function dropped_ref() { $o = new A; $d = new D('dropped_ref'); $o->r($d, $d = null); echo "back\n"; }
function nulls(&$x) { $x = null; echo "nulled\n"; }
function nulled() { $o = new A; $d = new D('nulled'); $o->r($d, nulls($d)); echo "back\n"; $d = new D('nulled2'); $o->v($d, nulls($d)); echo "back\n"; }
function thrown() { $o = new A; $d = new D('thrown'); try { $o->v($d, $o->boom()); } catch (Exception $e) { unset($e); echo "caught\n"; } $d = null; echo "end\n"; }
function order() { $o = new A; $a = new D('a'); $b = new D('b'); $o->v($a, $b); A::s($b); }
function shared() { $o = new A; $a = [1, 2]; $o->v($a); $b = $a; $b[] = 3; echo json_encode([$a, $b]), "\n"; }
by_value(); by_ref(); dropped(); dropped_ref(); nulled(); thrown(); order(); shared();
$o = new A; $g = new D('global'); $o->v($g); $g = null; echo "end\n";
