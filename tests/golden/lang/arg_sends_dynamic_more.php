<?php
// The same for constructors, magic calls, variadics, closures and functions
// declared later; what a later argument does comes after the check.
ini_set('zend.exception_ignore_args', '1');
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function g($n){echo "g$n\n"; return $n;} function &rg(){ static $x=1; echo "rg\n"; return $x;}
class C{ function __construct(&$a,$b=null,...$r){echo "ctor\n"; $a=9;} function __call($n,$a){echo "$n ",json_encode($a),"\n";} static function __callStatic($n,$a){echo "$n ",json_encode($a),"\n";}
 private function priv(&$a,$b){echo "priv\n";} function v($x,&...$r){echo "v\n"; foreach($r as &$q)$q=1;} }
class D2 extends C{ function __construct(){ parent::__construct(1,g(2)); } static function mk(){ return new static(); } function t(){ return parent::v(1,g(2),g(3)); } }
eval('function lt(&$a,$b=0,&...$c){echo "lt\n"; $a=5;}');
$o=new C($z); $c=function(&$a,$b=null){echo "clo\n";}; $af=fn(&$a,$b=null)=>print("af\n"); $fcc=lt(...); $fs='lt'; $cn='C';
foreach([
 fn()=>new C(1,g(2)), fn()=>new C(g(1),g(2)), fn()=>new C(b:g(2),a:1), fn()=>new C(b:g(2),a:g(1)), fn()=>new C(rg(),g(2)), fn()=>new $cn(1,g(2)), fn()=>new D2,
 fn()=>$o->priv(1,g(2)), fn()=>$o->nope(1,g(2)), fn()=>$o->nope(a:1,b:g(2)), fn()=>C::nope(1,g(2)), fn()=>C::nope(a:1,b:g(2)),
 fn()=>$o->v(1,2,g(3)), fn()=>$o->v(1,g(3),g(4)), fn()=>$o->v(x:1,y:2), fn()=>$o->v(x:1,y:g(2),z:g(3)), fn()=>$o->v(...[1,2],z:3), fn()=>$o->v(...[1,2],...[g(3)]), fn()=>D2::mk(),
 fn()=>lt(1,g(2)), fn()=>lt(g(1),g(2)), fn()=>lt(b:g(1),a:2), fn()=>lt(rg(),g(2)), fn()=>lt(b:g(1),a:rg()), fn()=>lt(c:g(1),zz:g(2)), fn()=>lt($q,1,g(2)), fn()=>lt($q,1,2,g(3)), fn()=>\lt(1,g(2)),
 fn()=>$c(1,g(2)), fn()=>$c(b:g(2),a:1), fn()=>$c->__invoke(1,g(2)), fn()=>$c->__invoke(b:g(2),a:1), fn()=>$af(1,g(2)), fn()=>$fcc(1,g(2)), fn()=>$fcc(b:g(2),a:1), fn()=>$fs(1,g(2)), fn()=>$fs(b:g(2),a:1),
 fn()=>$o->nope(...)(1,g(2)), fn()=>($o->v(...))(1,g(2),g(3)), fn()=>(new C($w))->v(1,g(2),g(3)), fn()=>$c(1,$undef), fn()=>$c(1,PHP_INT_MAX), fn()=>$c([1],[g(2)]), fn()=>$c("a$z",[g(2)]), fn()=>$c($z++,g(2)), fn()=>$c($z=1,g(2)), fn()=>$c(clone $o,g(2)), fn()=>$c($o?->x,g(2)),
 fn()=>$undef(1,g(2)), fn()=>nofn(1,g(2)), fn()=>nofn(a:1,b:g(2)), fn()=>$o::v(1,g(2),g(3)), fn()=>(function(){ return C::v(1,2,g(3));})->call($o),
 fn()=>$c(1,(function(){throw new Exception('later');})()), fn()=>$c($c(1,g(2)),g(3)), fn()=>'array_push'([1],g(2)), fn()=>'array_multisort'([1,2],g(3)), fn()=>'exec'('true',1,g(2)), fn()=>'end'(array:[1]), fn()=>'end'(foo:[1]), fn()=>'end'([1],foo:1), fn()=>'end'([1],array:g(1)),
 fn()=>(new ArrayObject([2,1]))->exchangeArray(array:[3]), fn()=>(new ReflectionFunction('lt'))->invoke(1,g(2)), fn()=>(new PDOStatementX)->bindParam(1,g(2)),
] as $i=>$f){ echo "#$i\n"; try{$f();}catch(Throwable $e){echo get_class($e),': ',$e->getMessage(),"\n";}}
set_error_handler(function($n,$m){echo "H $m\n"; throw new Exception('fromh');});
try{ $c(g(1),g(2)); }catch(Exception $e){echo $e->getMessage(),"\n",str_replace(__DIR__,'',$e->getTraceAsString()),"\n";}
try{ $c(b:g(1),a:g(2)); }catch(Exception $e){echo $e->getMessage(),"\n",str_replace(__DIR__,'',$e->getTraceAsString()),"\n";}
function many($c){ for($i=0;$i<4;$i++){ try{ $c(
  1,
  g($i)); }catch(Error $e){echo $e->getLine(),$e->getMessage(),"\n";} } } many($c); many(fn($a,$b)=>print("ok\n"));
class M1{function m($a,$b){echo "M1\n";}} class M2{function m(&$a,$b){echo "M2\n";}} foreach([new M1,new M1,new M2,new M1,new M2] as $m){ try{ $m->m(1,g(2)); }catch(Error $e){echo $e->getMessage(),"\n";} }
