<?php
// The frameless min()/max() and the called ones differ where the order is partial.
namespace N; $f='min';$g='max'; $a=5;$b=true;
echo "m1: ",json_encode([\min(5,true),min(5,true),$f(5,true),$f(...[5,true]),\min(...[5,true]),\call_user_func('min',5,true),\min([5,true]),\min($a,$b),$f($a,$b),\min(5,true,true)]),"\n";
echo "m2: ",json_encode([\max(5,true),max(5,true),$g(5,true),$g(...[5,true]),\max(...[5,true]),\call_user_func('max',5,true),\max([5,true]),\max($a,$b),$g($a,$b),\max(5,true,true)]),"\n";
$a=NAN;$b="x"; $j=fn($v)=>\json_encode($v,JSON_PARTIAL_OUTPUT_ON_ERROR);
echo "m3: ",$j([\max(NAN,"x"),$g(NAN,"x"),\max([NAN,"x"]),\max($a,$b),$g($a,$b),$g(NAN,"x",1)]),"\n";
echo "m4: ",$j([\min(NAN,"x"),$f(NAN,"x"),\min([NAN,"x"]),\min($a,$b),$f($a,$b)]),"\n"; echo "m5: ",$j([\max("x",NAN),$g("x",NAN),\max(["x",NAN]),\max($b,$a),$g($b,$a),$f("x",NAN)]),"\n"; echo "m6: ",$j([$g(1,NAN),$g(NAN,1),$f(1,NAN),$f(NAN,1)]),"\n";
