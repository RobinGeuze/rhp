<?php
// Order of destruction in large and shared data, closures' static variables, SplObjectStorage and WeakMap.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class D{public $p;function __construct(public $n,$p=null){$this->p=$p;}function __destruct(){echo $this->n," ";}}
function t($name,$f){echo "\n$name: ";$f();echo "|";}
t('shared20',function(){$a=[];for($i=0;$i<20;$i++){$x=new stdClass;$x->d=new D(100-$i);$a[]=[$x,$x];$x=null;}$a=array_reverse($a);$a=null;echo "after";});
t('refs20',function(){$a=[];for($i=0;$i<20;$i++){$x=new D($i);$a[]=&$x;$a["b$i"]=&$x;unset($x);}$a=array_reverse($a);$a=null;echo "after";});
t('big nest',function(){$a=[];for($i=0;$i<5;$i++){$a[]=[new D("x$i"),range(1,200),str_repeat('a',3),array_fill(0,100,new stdClass)];}$a=array_reverse($a);$a=null;echo "after";});
t('arrayit',function(){$a=new ArrayIterator([new D(1),new D(2)]);$b=[new D(0),$a,new D(3)];$b[]=new D(-1);$a=null;$b=array_reverse($b);$b=null;echo "after";});
t('objstore',function(){$s=new SplObjectStorage;$s[new D(1)]=new D(2);$s[new D(3)]=new D(4);$b=[new D(5),$s,new D(0)];$s=null;$b=array_reverse($b);$b=null;echo "after";});
t('fixed',function(){$s=SplFixedArray::fromArray([new D(1),new D(2)]);$b=[new D(5),$s,new D(0)];$s=null;$b=array_reverse($b);$b=null;echo "after";});
t('heap',function(){$s=new SplMinHeap;foreach([3,1,2] as $i)$s->insert([$i,new D($i)]);$b=[new D(5),$s,new D(0)];$s=null;$b=array_reverse($b);$b=null;echo "after";});
t('pq',function(){$s=new SplPriorityQueue;foreach([3,1,2] as $i)$s->insert(new D($i),$i);$b=[new D(5),$s,new D(0)];$s=null;$b=array_reverse($b);$b=null;echo "after";});
t('statics',function(){$f=function(){static $x;$x??=new D('st');};$f();$g=new D('c');$h=function()use($g){static $y;$y??=new D('sty');return $g;};$h();$g=null;$b=[new D(5),$f,$h,new D(0)];$f=$h=null;$b=array_reverse($b);$b=null;echo "after";});
t('weakmap',function(){$w=new WeakMap;$k=new stdClass;$w[$k]=[new D('v1'),new D('v0')];$k2=new D('k2');$w[$k2]=new D('v2');$b=[new D(9),$k,$k2,new D(8)];$k=$k2=null;$b=array_reverse($b);$b=null;echo "after";});
t('weakmap2',function(){$w=new WeakMap;$ks=[];for($i=0;$i<4;$i++){$ks[]=$k=new D("k$i");$w[$k]=new D("v$i");}$k=null;$w2=new WeakMap;foreach($ks as $k)$w2[$k]=new D("w".$k->n);$k=null;$ks=array_reverse($ks);$ks=null;echo "after";});
t('weakmap3',function(){$w=new WeakMap;$ks=[];for($i=0;$i<4;$i++){$ks[]=$k=new stdClass;$w[$k]=new D("v$i");}$k=null;$w=null;echo "after";});
t('chain',function(){$x=null;for($i=0;$i<50;$i++){$x=new D($i,$x);}$x=null;echo "after";});
t('chain2',function(){$x=null;for($i=0;$i<50;$i++){$x=[new D($i),$x];}$x=null;echo "after";});
t('excprev',function(){try{try{throw new Exception(new D('m')->n);}finally{$z=new D('z');throw new Exception('2');}}catch(Exception $e){}unset($e);echo "after";});
t('fibers',function(){$f=[];for($i=0;$i<3;$i++){$f[$i]=new Fiber(function()use($i){$l=new D("l$i");try{Fiber::suspend(new D("s$i"));}finally{echo "fin$i ";$q=new D("q$i");}});$f[$i]->start();}$f=array_reverse($f);$f=null;echo "after";});
t('gens',function(){$g=function($i){$l=new D("l$i");try{yield new D("s$i")=>new D("v$i");}finally{echo "fin$i ";$q=new D("q$i");}};$a=[];for($i=0;$i<3;$i++){$a[$i]=$g($i);$a[$i]->current();}$a=array_reverse($a);$a=null;echo "after";});
t('yfrom',function(){$in=function(){$l=new D("in");try{yield 1;yield 2;}finally{echo 'fi ';}};$out=function()use($in){$o=new D("out");try{yield from $in();}finally{echo 'fo ';}};$a=$out();$a->next();$a=null;echo "after";
 $i=$in();$x=$out;$y=(function()use($i){$o=new D("o2");yield from $i;})();$z=(function()use($i){$o=new D("o3");yield from $i;})();$y->current();$z->current();$i=null;$y=null;echo "m ";$z=null;echo "after";});
t('ext',function(){$a=[new D(1),new D(2),new D(3),new D(4)];array_splice($a,1,2,[new D(5)]);echo "s ";sort($a);array_shift($a);echo "t ";$a=array_unique([new D(7),2,2],SORT_REGULAR);echo "u ";});
t('usort',function(){$a=[new D(3),new D(1),new D(2)];usort($a,function($x,$y)use(&$a){$a=null;return $x->n<=>$y->n;});echo "s ";$a=null;echo "after";});
t('walk',function(){$a=[new D(3),new D(1),new D(2)];array_walk($a,function(&$x){$x=new D('n'.$x->n);});echo "s ";$a=null;echo "after";});
t('ob',function(){ob_start(function($b){static $k;$k??=new D('obk');return $b;});echo "in ";ob_end_flush();echo "after";});
echo "\n";

class Repo{public $cache;public $tx;public $conn;function __construct($n){$this->conn=new D('conn');$this->tx=new D('tx');$this->cache=range(1,$n);}}
foreach([10,60,70,1000] as $n){ $r=new Repo($n);$r=null;echo "after $n\n";}
class Req{public $cfg;public $h=[];public $out;public $lock;function __construct($k){$this->lock=new D('lock');$this->out=new D('out');for($i=0;$i<$k;$i++){$o=new stdClass;$o->i=$i;$this->h[]=$o;$this->cfg[]=$o;}}}
foreach([5,15,17,40] as $n){ $r=new Req($n);$r=null;echo "after $n\n";}
// closures with static variables
class L{public $f;public $a;public $b;function __construct(){$this->b=new D('b');$this->a=new D('a');$this->f=function(){static $n=0;return ++$n;};($this->f)();}}
$l=new L;$l=null;echo "after\n";
