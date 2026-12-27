<?php
// A dynamic call of a method takes no native stack in php: deep recursion through it.
class A { public $f=[]; function __construct(){ $this->f['a']=$this->x(...); $this->f['b']=fn($n)=>$n?($this->f['b'])($n-1):0; $this->f['c']=[$this,'y']; }
 function x($n){ return $n ? ($this->f['a'])($n-1) : 'ok'; }
 function y($n){ return $n ? ($this->f['c'])($n-1) : 'ok'; }
 function z($n){ return $n ? \call_user_func([$this,'z'],$n-1) : 'ok'; }
 function w($n){ return $n ? \call_user_func($this->w(...),$n-1) : 'ok'; }
 function v($n){ return $n ? \call_user_func_array($this->v(...),[$n-1]) : 'ok'; } }
ini_set('memory_limit',-1);
$a=new A; foreach (['x','y','z','w','v'] as $m) { try { echo $m,$a->$m(10000),"\n"; } catch (Error $e) { echo $m,' ',count($e->getTrace()),"\n"; } }
try { echo ($a->f['b'])(10000),"\n"; } catch (Error $e) { echo 'b ',count($e->getTrace()),"\n"; }
