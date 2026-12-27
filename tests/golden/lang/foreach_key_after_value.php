<?php
// foreach assigns the key after the value, and after the destructor of what the
// value replaced; an iterator's key() runs before both.
class DK { function __destruct() { $GLOBALS['k'] = 'K'; } } $v = new DK; foreach (['q' => 5] as $k => $v) { var_dump($k); }
class I implements Iterator{ public $i=0; function rewind():void{} function valid():bool{return $this->i<2;} function next():void{$this->i++;}
function current():mixed{ return "c$this->i"; } function key():mixed{ global $v; echo "[key sees $v]"; return $this->i; } }
$v='old'; foreach(new I as $k=>$v) echo "$k=>$v\n";
class D { public $s; function __construct(public $n){} function __destruct(){ echo "~{$this->n} "; global $v,$k; if($this->n=='chg'){ $v='changed'; $k='K'; } } }
foreach(['a'=>1,'b'=>new D('chg'),'c'=>3,'d'=>4] as $k=>$v){ echo $k,is_object($v)?'o':$v,' '; } echo "\n";
$x=['a'=>new D('chg'),'b'=>2]; foreach($x as $k=>$v){ $x=null; echo $k,' '; } var_dump($k,$v);
$v=new D('chg'); foreach(['q'=>5] as $k=>$v){ var_dump($k,$v); }
function f(){ $o=new D('old'); $k=new D('oldk'); foreach(['q'=>1] as $k=>$o){ echo "body "; } }
f(); echo "\n";
function g(){ $a=['x'=>1,'y'=>[2]]; foreach($a as $a['x']=>$a['y']){ echo json_encode($a); } $o=new stdClass; foreach([1,2] as $o->k=>$o->v); var_dump($o); foreach([[1,[2]],[3,[4]]] as [$p,[$q]]) echo $p,$q; } g();
$r=&$s; $s=[1,2]; foreach($s as $r){ echo json_encode($s); } echo "\n";
class T{ public int $i=0; public ?D $d=null; static int $st=0; }
$t=new T; $ri=&$t->i; try{ foreach([1,'2',2.0,true,'x'] as $ri) var_dump($t->i);}catch(TypeError $e){echo $e->getMessage(),"\n";}
$rs=&T::$st; try{ foreach(['5'=>1,'k'=>2] as $rs=>$vv) var_dump(T::$st);}catch(TypeError $e){echo $e->getMessage(),"\n";}
unset($t); foreach([1,'zz'] as $ri) echo $ri; echo "\n";
function cyc(){ $o=new D('c'); $o->s=$o; foreach([1] as $o); } cyc(); var_dump(gc_collect_cycles());
function cyc2(){ $o=new D('c'); $o->s=$o; $z=&$o; foreach([1] as $z); } cyc2(); var_dump(gc_collect_cycles());
$h=[1,2,3,4,5]; unset($h[0],$h[4]); foreach($h as $k=>$v) echo "$k$v "; unset($h[1],$h[2],$h[3]); foreach($h as $v) echo 'never'; var_dump($v);
$y=[1,2,3]; $yy=&$y[1]; foreach($y as $k=>$v){ $yy=$k*10; $y[]=1; echo $v,' ';} echo count($y),"\n"; foreach($y as $k=>$yy){ echo $yy; } var_dump($y);
foreach([1,2,3] as $v){ foreach([4,5] as $v){ if($v==5) continue 2; echo $v; } } echo "\n";
function st(){ static $v; foreach([1,2] as $v); return $v; } echo st(),st(),"\n"; $m=[1,2]; foreach($m as $m) { var_dump($m);} 
$self=[1]; $self[]=&$self; foreach($self as $sv) echo gettype($sv); echo "\n";
$cl=function() use(&$cv){ foreach(['p'=>new D('cl'),'q'=>2] as $cv=>$z) echo $cv; }; $cl(); echo $cv,"\n";
function gg(){ foreach([new D('g1'),new D('g2')] as $v) return 1; } gg(); echo "\n"; $z=null; foreach([new D('h1'),new D('h2')] as $z) break; echo "br "; $z=0; echo "\n";
