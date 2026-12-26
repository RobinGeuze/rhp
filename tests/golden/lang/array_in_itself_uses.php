<?php
// What reads, copies, compares, writes and collects arrays that hold themselves
// without a reference.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
// every consumer of an array that holds itself directly
class D{public $n; function __destruct(){echo "D\n";}}
function mk(){ $a=[1,'k'=>'v']; $t=&$a; $a['s']=$t; return $a; }
$a=[1,'k'=>'v']; $t=&$a; $a['s']=$t; unset($t);
print_r($a); var_dump($a); var_export($a); echo "\n"; debug_zval_dump($a);
$t2=function($f){ try{ $r=$f(); echo is_array($r)?count($r):var_export($r,true),"\n"; }catch(Throwable $e){echo get_class($e),': ',$e->getMessage(),"\n";} };
$b=[1,'k'=>'v']; $t=&$b; $b['s']=$t; unset($t);
$t2(fn()=>$a==$b); $t2(fn()=>$a<=>$b); $t2(fn()=>$a===$b); $t2(fn()=>$a===$a); $t2(fn()=>$a==$a);
$t2(fn()=>json_encode($a)); $t2(fn()=>json_encode($a,JSON_PARTIAL_OUTPUT_ON_ERROR)); $t2(fn()=>json_last_error_msg());
$t2(fn()=>http_build_query($a));
$t2(fn()=>count($a,1));
$t2(fn()=>array_merge_recursive($a,$b)); $t2(fn()=>array_replace_recursive($a,$b));
$t2(fn()=>in_array($b,$a)); $t2(fn()=>array_search($b,$a)); $t2(fn()=>array_unique($a)); $t2(fn()=>implode(',',$a));
$t2(fn()=>count((array)(object)$a)); $t2(fn()=>array_sum($a)); $t2(fn()=>max($a,$b)===$a);
$t2(fn()=>count(iterator_to_array(new ArrayIterator($a))));
$o=(object)$a; var_dump($o); print_r($o); $c=clone $o; $t2(fn()=>$o==$c); 
$t2(fn()=>strlen(serialize($a)));
echo serialize($a),"\n";
$x=$a; $x['new']=1; var_dump(count($x),count($a),count($x['s']));
$a['s']['s']['z']=3; var_dump($a);
$c=(function(){ $a=[new D]; $t=&$a; $a[]=$t; return $a;})(); echo "ret\n"; $c=null; echo "null\n"; var_dump(gc_collect_cycles());
usort($b,fn($p,$q)=>0); var_dump(count($b)); 
extract(['zz'=>$a]); var_dump(count($zz)); define('K',1); 
try{ define('R',$a); var_dump(count(R)); }catch(Throwable $e){echo $e->getMessage(),"\n";}
class Q{public $a=[1]; public static $s=[1];}
$o=new Q; $r=&$o->a; $o->a[]=$r; var_dump($o);
$r2=&Q::$s; Q::$s[]=$r2; var_dump(Q::$s);
$o=new Q; $o->a[]=$o->a; var_dump($o);
$g=[1]; $q=&$GLOBALS['g']; $GLOBALS['g'][]=$q; var_dump($g);
$a=[1]; $r=&$a; $a+=[5=>$r]; var_dump($a);
$a=[1]; $r=&$a; $a=[2,$r]; var_dump($a);
$a=[1]; $r=&$a; [$a[],$a['z']]=[$r,$r]; var_dump($a);
$a=[1]; $r=&$a; $a['n']??=$r; var_dump($a);
$a=[1]; $a['x']=&$a; $a['x']['x']['y']=5; var_dump($a);
