<?php
// A call whose result nobody uses makes no generator: its frame just goes.
class Foo { function __destruct() { echo "~Foo#", spl_object_id($this), " "; } } function ids(){ $z=[]; for($i=0;$i<6;$i++){ $z[]=$q=new stdClass; echo spl_object_id($q)," ";} echo "\n"; } class P{ function __construct(public $a, public $b=new Foo){ yield 1; } } 
error_reporting(0);
function g($a = new Foo, $b = new Foo) { $l = new Foo; yield 1; }
$g = g(); $g = null; ids(); g(); ids(); $g = g(); $g->current(); $g = null; ids(); $p = new P(new Foo); $p = null; ids(); new P(1); ids(); try { new P(...[new Foo, 'c' => 1]); } catch (Error $e) { echo $e->getMessage(); $e = null; } ids();
