<?php
// The arguments of call_user_func() belong to the callee alone.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n}#",spl_object_id($this)," "; }}
function fn1($a,$b=null){ $l=new D('l'); } function fv(...$a){ $l=new D('l'); echo '- '; } function th($a){ throw new Exception('e'); } function &r(&$a){ $a=1; return $a; } function same($a){ return $a; }
// The handles the next objects get: the last freed first.
function ids() { $a = []; for ($i = 0; $i < 6; $i++) $a[] = new stdClass; echo '['; foreach ($a as $o) echo spl_object_id($o), ' '; echo "]\n"; }
function c0(){ $v=[new D('p'),new D('b')]; call_user_func_array('fn1',$v); $v=null; ids(); } c0();
function c1(){ try { call_user_func('th',new D('p')); } catch(Exception $e){ echo $e->getMessage(),count($e->getTrace()),count($e->getTrace()[0]['args']??[]); $e=null; } ids(); } c1();
function c3(){ call_user_func_array('fn1',[1,'b'=>2,3]); } try { c3(); } catch(Error $e){ echo $e->getMessage(); }
function c4(){ call_user_func_array('fn1',['b'=>2,'a'=>new D('a')]); call_user_func_array('fn1',5); } try { c4(); } catch(Error $e){ echo $e->getMessage(); }
function c5(){ $r=call_user_func('same',new D('p')); echo 'k '; $r=null; ids(); } c5();
function c6(){ call_user_func('same',new D('p')); echo 'k '; ids(); } c6();
