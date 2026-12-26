<?php
// What a call_user_func_array() with `[&$this]` or an array_slice() of
// references passes to a by-reference parameter.
function f(&$q){ }
class H { function r(&$q){}
 function a(){ echo "a\n"; call_user_func_array('f',[&$this]); }
 function b(){ echo "b\n"; call_user_func_array([$this,'r'],[&$this]); }
 function c(){ echo "c\n"; $x=[&$this]; call_user_func_array('f',$x); }
 function d(){ echo "d\n"; $this->pass([&$this]); }
 function e(){ echo "e\n"; $a=[$this]; $x=[&$a[0]]; $this->pass($x); }
 function g(){ echo "g\n"; $a=[$this]; $x=[&$a[0]]; unset($a); $this->pass($x); }
 function pass($args){ echo "1 "; call_user_func_array('f',$args); echo "2 "; call_user_func_array('f',array_slice($args,0,1)); echo "3 "; call_user_func_array('f',$args); }
}
$h=new H; foreach(['a','b','c','d','e','g'] as $m) $h->$m();
echo "h\n"; $s=1; $h->pass([&$s]); function mk(){ $l=1; return [&$l]; } echo "i\n"; $h->pass(mk());

function set(&$q){ $q=9; }
$s=1; $a=[&$s]; echo "A "; call_user_func_array('set',array_slice($a,0,1)); echo $s,"\n";
$s=1; $a=[&$s,2]; echo "B "; call_user_func_array('set',array_slice($a,0,1)); echo $s,"\n";
function slice($x){ call_user_func_array('set',array_slice($x,0,1)); } $s=1; echo "C "; slice([&$s]); echo $s,"\n"; $s=1; echo "D "; slice([&$s,2]); echo $s,"\n";
function l(){ $s=1; echo "E "; slice([&$s]); echo $s,"\n"; } l();
function made(){ $l=1; return [&$l]; } echo "F "; slice(made()); echo "\n";
var_dump(array_slice([&$s],0,1));
