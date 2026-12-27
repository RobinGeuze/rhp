<?php
// `$t = &$a; $a[] = $t;`: the array becomes its own element, as php reads the
// value after it has separated the containers of the write.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
$a=[1]; $t=&$a; $a[]=$t; var_dump($a); print_r($a); echo count($a),"\n";
unset($t); var_dump($a);
$a=[]; $t=&$a; $a['k']['l']=$t; var_dump($a);
$a=[[1]]; $u=&$a[0]; $u[]=$a; var_dump($a);
$a=[1]; $r=&$a; $a[0]=$r; var_dump($a);
$a=[1]; $r=&$a; $a[0]=$a; var_dump($a);
$a=[1]; $r=&$a; $a[]=$a; $a[]=$a; var_dump($a);
$a=[1]; $r=&$a; array_push($a,$r); var_dump($a);
function f(&$x){ $x[]=$x; $y=&$x; $x['q']=$y; return $x;} $z=[1]; var_dump(f($z));
$a=[]; $a[]=$a; var_dump($a);
unset($a, $t);
class P{public array $t=[1]; public $u=[1]; public ?P $n=null; static array $st=[1]; private $pp=[1]; function m(){ $r=&$this->pp; $this->pp['x']['y']=$r; $r['q'][]=$r; return $this;}}
$o=new P; $r=&$o->t; $o->t['a']=$r; $o->t['b']['c']=$r; print_r($o); $r=&$o->u; $o->u['a']=$r; $r['b']=$r; print_r($o); print_r((new P)->m());
$r=&P::$st; P::$st['a']=$r; P::$st['b']['c']=$r; print_r(P::$st);
$a=['o'=>new P]; $t=&$a; $a['o']->u[]=$t; var_dump($a); $a=['o'=>new P]; $t=&$a; $a['o']->u=$t; var_dump($a);
$a=['o'=>new P]; $t=&$a; $a['o']->dyn=1; $a['o']->t=$t; print_r($a);
$a=[1]; $t=&$a; $x=($a['r']=$t); var_dump($x,$a); $a[]=$t; print_r($a); $a[0]=$t; print_r($a);
$a=[1]; $t=&$a; $a[null]=$t; print_r($a); $a=[1]; $t=&$a; $a[1.0]=$t; $a[true]=$t; $a['7']=$t; print_r($a);
$a=[1]; $t=&$a; $a[$undef]=$t; print_r($a);
$a=[1]; $t=&$a; $t[]=$a; print_r($a); $a=[1]; $t=&$a; $t[]=$t; print_r($a);
$a=[1,[2]]; $t=&$a[1]; $a[1][]=$t; $a[1]['x']['y'][]=$t; print_r($a); $a=[[]]; $t=&$a; $s=&$a[0]; $s[]=$t; print_r($a); print_r($s);
$a=['s'=>'str']; $t=&$a; try{ $a['s']['x']=$t; }catch(Error $e){echo $e->getMessage(),"\n";} try{$a['s'][0]=$t;}catch(Error $e){echo $e->getMessage(),"\n";}
$a=[PHP_INT_MAX=>1]; $t=&$a; try{ $a[]=$t; }catch(Error $e){echo $e->getMessage(),"\n";} print_r($a);
$a=new ArrayObject([1]); $t=&$a; $a[]=$t; print_r($a); $$k=[1]; 
$n='vv'; $$n=[1]; $t=&$$n; $$n['x']=$t; ${$n}['x']=$t; print_r($vv);
function g(){ static $s=[1]; $t=&$s; $s[]=$t; return $s;} print_r(g()); print_r(g());
function h(){ global $gg; $gg=[1]; $t=&$gg; $gg['z']=$t; $GLOBALS['gg']['w']=$t;} h(); print_r($gg);
$tn = &$nn; $nn[] = $tn; var_dump($nn);
$ts = &$ns; $ns['a']['b'] = $ts; var_dump($ns);
$x = null; $y = &$x; $z['k'][] = $y; var_dump($z);
