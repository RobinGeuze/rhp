<?php
// Array literals whose keys are known while compiling: values, order, appends,
// and what an exception among the values lets go of.
set_error_handler(function ($n, $m) { echo "[$m]
"; return true; });
class D{ function __construct(public $n){} function __destruct(){ echo "~$this->n "; } }
function t(){ throw new Exception('t'); } function &r(){ static $z=5; return $z; } function g(){ yield 1; return 2; }
$x=1; $k='kk'; $arr=[1];
var_dump(['a'=>$x,'b'=>$x=2,'c'=>$x++,'d'=>$x], ['5'=>$x,'a'=>$u,3,'x'=>r(),'y'=>null,'z'=>true], [$x,$arr,r(),$u,'s'], ['a'=>$x,'a'=>$arr], [$x,2=>$x], [1=>$x,0=>$x], [0=>$x,1=>$x]);
$q=[5=>$x,$x]; $q[]=1; var_dump($q); $q=['a'=>$x]; $q[]=1; $q['a']=3; var_dump($q, [-5=>$x,$x]);
try{ $z=['a'=>new D(1),'b'=>new D(2),'c'=>t()]; }catch(Exception $e){ echo "c\n"; } try{ $z=[new D(1),[new D(2),new D(3)],t()]; }catch(Exception $e){ echo "c\n"; } unset($e);
$z=['a'=>new D(1),'b'=>new D(2)]; $z=['b'=>$z['a'],'c'=>new D(5)]; echo "x\n"; $z=null; echo "\n"; [new D(8),new D(9)]; echo "\n";
function gen(){ $r=['a'=>yield 1,'b'=>yield 2, 'c'=>(yield 3)]; return $r; } $g=gen(); $g->send('A'); $g->send('B'); $g->send('C'); var_dump($g->getReturn());
foreach([1,2] as $i){ $l=['k'=>$i,'s'=>"v$i",'n'=>['m'=>$i,'o'=>[$i,$i]]]; echo json_encode($l); $l['k']=9; $l['n']['m']=7; } echo "\n";
['a'=>$p,'b'=>$o]=['a'=>$x,'b'=>$k]; echo $p,$o,"\n"; [$p,$o]=[$o,$p]; echo $p,$o,"\n"; $f=fn($x)=>['v'=>$x,'w'=>fn()=>$x]; echo $f(3)['w'](),"\n"; $n=null; $m=['a'=>match($x){1=>'one',default=>'d'},'b'=>$n?->foo,'c'=>$n??'dd','e'=>$x>1?'gt':'le','h'=>$x&&$k,'i'=>(string)$x,'j'=>-$x,'l'=>!$x]; var_dump($m);
$self=['me'=>&$self]; echo count($self),"\n"; $big=['a'=>$x,'b'=>1,'c'=>1,'d'=>1,'e'=>1,'f'=>1,'g'=>1,'h'=>1,'i'=>1]; unset($big['b']); $big['z']=1; echo json_encode($big),"\n"; $o1=new D(7); $w=[$o1,'n']; $o1=null; echo "held\n"; $w=1; echo "\n"; end($big); echo key($big); var_dump([PHP_INT_MAX=>$x,'a'=>1]); try{ var_dump([PHP_INT_MAX=>$x,$x]);}catch(Error $e){echo $e->getMessage();}
