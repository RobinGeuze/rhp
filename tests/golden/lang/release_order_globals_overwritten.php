<?php
// An object whose shutdown destructor overwrites the global that holds it is not freed there: what it holds is destructed in order of creation.
class D{public $p;public $q=[];function __construct(public $n,$p=null){$this->p=$p;}function __destruct(){echo "~",$this->n,"#",spl_object_id($this),"\n";}function m(...$a){return $a[0]??null;}function need($x){}function self(){return $this;}function typed(int $x){}static function sneed($x){}}
class T extends D{function __destruct(){parent::__destruct();throw new Exception("dt");}}
class C extends D implements IteratorAggregate{function getIterator():Iterator{foreach($this->q as $k=>$v)yield $k=>$v;yield 1=>new D("it");}function gen($x=1){try{yield $x;}finally{echo "gfin\n";}}}
function h(){$o=new stdClass;echo "h",spl_object_id($o),"\n";}
function gg($x,$n){$l=new D("gl$n");try{$r=yield $x;yield $r;yield 3;}finally{echo "gf$n\n";}}
function thr(){throw new Exception("thr");}
function id($x=null){return $x;} function need($a,$b){} function tint(int $a){}
function t($n,$f){echo "--$n\n";try{$f();}catch(Throwable $e){echo get_class($e),"\n";unset($e);}echo ".\n";}
class E extends D{function __destruct(){parent::__destruct();$GLOBALS['O']=null;}} $O=new E('O');$O->p=new D('Op');$O->q=new D('Oq');function f(){global $A,$O;}f();echo "end
";
