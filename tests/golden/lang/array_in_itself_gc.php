<?php
// The collector and arrays that hold themselves without a reference.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
for($i=0;$i<3;$i++){ $a=[1]; $a['x']=&$a; unset($a);} var_dump(gc_collect_cycles());
for($i=0;$i<3;$i++){ $a=[1]; $t=&$a; $a[]=$t; unset($a,$t);} var_dump(gc_collect_cycles());
class D{function __destruct(){echo "D\n";}}
$a=[new D]; $t=&$a; $a[]=$t; unset($a,$t); echo "u\n"; var_dump(gc_collect_cycles());
$a=[1]; $a['x']=&$a; $b=[1]; $b['x']=&$b;
foreach(['==','<=>'] as $op) try { var_dump($op=='=='?$a==$b:$a<=>$b);} catch(Error $e){echo $e->getMessage(),"\n";}
$c=$a; $d=$c; unset($a); var_dump($c,$d);
array_walk_recursive($c,function(&$v){echo $v;});
var_dump(array_merge_recursive($c,$d));
echo "-- handles\n";
class E { public $n; }
function b() { $a = [new E]; $a[] = &$a; } b(); var_dump(gc_collect_cycles()); var_dump(new E);
function c() { $a = [new E]; $t = &$a; $a[] = $t; } c(); var_dump(gc_collect_cycles()); var_dump(new E);
function d() { $a = [new D]; $t = &$a; $a['k']['l'] = $t; } d(); var_dump(gc_collect_cycles()); var_dump(new E);
