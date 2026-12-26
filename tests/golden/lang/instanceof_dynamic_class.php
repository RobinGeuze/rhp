<?php
// instanceof with a class known at run time, and by-reference named arguments.
set_error_handler(function ($n, $m) { echo "  $n: $m
"; return true; });
class A{} try{ var_dump($u instanceof $u2); }catch(Error $e){ echo $e->getMessage(),"\n"; } $n=null; $o=new A; foreach([null,5,[],'A',$o,1.5] as $c){ try{ var_dump($n instanceof $c, $o instanceof $c); }catch(Error $e){ echo $e->getMessage(),"\n"; } }
function z(){ try{ var_dump($u instanceof $u2); }catch(Error $e){ echo $e->getMessage(),"\n"; } try{ var_dump(5 instanceof $u2); }catch(Error $e){ echo $e->getMessage(),"\n"; } } z();

class A2{} const K=5; var_dump(K instanceof A2, PHP_EOL instanceof A2, null instanceof A2, [] instanceof A2, 'x' instanceof $nope, A2::class instanceof A2);
function r(&$x){$x=1;} class O{function r(&$x){$x=1;} static function s(&$x){$x=2;} function v($x){}} $o=new O; $m='r'; $o->r(x:$q1); $o->$m(x:$q2); O::s(x:$q3); $f='r'; $f(x:$q4); (new O)->r(x:$q5); $c=function(&$z){$z=9;}; $c(z:$q6); $o->$m(...[],x:$q7); $p='preg_match'; $p(pattern:'/a/',subject:'a',matches:$mm); $s="s"; O::$s(x:$q8);
var_dump(get_defined_vars()['q1']??0,$q2,$q3,$q4,$q5,$q6,$q7,$mm);
$x=[$a,$b]=$und; var_dump($x); $x=['k'=>$a]=['k'=>$z1]; $o->p=$o->q=$und; $n='zz'; $o->$n=$o->$n=$und; $$n=$k=$und; $arr[]=$arr['x']=$und; static fn()=>$g=$h=$und;
$y=($x=$y1)+($x=5); var_dump($y); $i=1; $j=$i=$i+1; $w=$i; $v=($t=$w).($w=7); var_dump($v);

