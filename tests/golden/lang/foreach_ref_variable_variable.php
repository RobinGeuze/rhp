<?php
// foreach by reference over a variable variable writes to that variable.
set_error_handler(function ($n, $m) { echo "$m
"; return true; });
function f(){ $m=['a','b']; $d=['x']; foreach(['m','d'] as $v){ foreach($$v as $i=>&$n){ $n.='|'.$i; } } var_dump($m,$d); }
f();
function g(){ $m=['a','b']; $v='m'; foreach($$v as &$n){ $n.='!'; } unset($n); echo json_encode($m); $o=(object)['p'=>[1,2]]; foreach($o->p as &$n) $n++; unset($n); $k='p'; foreach($o->$k as &$n) $n++; echo json_encode($o); $a=['q'=>[1]]; foreach($a['q'] as &$z) $z=9; echo json_encode($a); foreach($nw as &$z); foreach($GLOBALS['gg'] as &$z) $z=4; }
$gg=[1,2]; g(); echo json_encode($gg); $vv='gg'; foreach($$vv as &$x) $x=7; echo json_encode($gg);
echo "
"; $u = "undefined"; foreach ($$u as &$x) {} var_dump($undefined);
$y = new ArrayObject([1]); $u = "y"; foreach ($$u as &$x) { $x = 5; } unset($x); echo json_encode($y), "
";
