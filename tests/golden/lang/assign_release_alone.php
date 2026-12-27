<?php
// What an assignment replaces is destructed at once, when the variable alone
// holds the new value.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class E1{ function __construct(public $f){} function __destruct(){ echo "~E1 "; ($this->f)(); echo "."; } }
class D{ function __destruct(){ echo "~D "; } }
class P{ public $p; public static $s; }
$ga=new E1(function(){ $GLOBALS['ga']=null; }); $ga=new D; echo "1\n";
$GLOBALS['gb']=new E1(function(){ $GLOBALS['gb']=null; }); $GLOBALS['gb']=new D; echo "2\n";
$a=['k'=>new E1(function(){ $GLOBALS['a']['k']=null; })]; $a['k']=new D; echo "3\n";
$o=new P; $o->p=new E1(function(){ global $o; $o->p=null; }); $o->p=new D; echo "4\n";
P::$s=new E1(function(){ P::$s=null; }); P::$s=new D; echo "5\n";
$a=['k'=>['j'=>new E1(function(){ $GLOBALS['a']['k']['j']=null; })]]; $a['k']['j']=new D; echo "6\n";
$o->p=['k'=>new E1(function(){ global $o; $o->p['k']=null; })]; $o->p['k']=new D; echo "7\n";
$n='gg'; $$n=new E1(function(){ $GLOBALS['gg']=null; }); $$n=new D; echo "8\n";
function f(){ $l=new E1(function() use(&$l){ $l=null; }); $l=new D; echo "9\n"; static $z; $z=new E1(function() use(&$z){ $z=null; }); $z=new D; echo "10\n"; } f();
[$q]=[new E1(function(){ $GLOBALS['q']=null; })]; [$q]=[new D]; echo "11\n";
$n='p'; $o->$n=new E1(function(){ global $o; $o->p=null; }); $o->$n=new D; echo "12\n";
$x=$ga=new E1(function(){ $GLOBALS['ga']=null; }); $x=null; $ga=[new D]; echo "13\n";
foreach([new E1(function(){ $GLOBALS['v']=null; }),new D] as $v); echo "14\n"; unset($v); echo "15\n";
class D2{ function __construct(public $n){} function __destruct(){ echo "~$this->n "; if($this->n==1) $GLOBALS['ga']=0; } }
class E2{ function __destruct(){ echo "~E "; $GLOBALS['ga']=0;} }
$ga=new D2(1); $ga=new D2(2); echo "\n"; $x=new D2(3); $y=new D2(4); var_dump($x,$y); $x=$y=null; echo "\n";
$ga=new D2(1); $ga=new stdClass; echo "\n"; $x=new D2(3); $y=new D2(4); var_dump($x,$y); $x=$y=null; echo "\n";
$ga=new E2; $gb=new D2(2); $ga=$gb; $gb=null;  echo "\n"; $x=new D2(3); $y=new D2(4); var_dump($x,$y);
