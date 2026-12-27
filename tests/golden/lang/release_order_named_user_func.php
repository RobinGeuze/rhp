<?php
// call_user_func() with named arguments, and what zpp made strings.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n} "; }}
function fv(...$a){ $l=new D('l'); echo "- "; }
function fn1($a=1,$b=2){ $l=new D('l'); echo "- "; }
call_user_func_array('fv',[new D('p'),'x'=>new D('b')]); echo "\n";
call_user_func_array('fv',[new D('p'),new D('b')]); echo "\n";
call_user_func_array('fn1',['a'=>new D('p'),'b'=>new D('b')]); echo "\n";
$a=[new D('p'),'x'=>new D('b')]; call_user_func_array('fv',$a); echo "|"; $a=null; echo "\n";
echo "Z ";

call_user_func('fv', new D('p'), b: new D('b')); echo "\n";
class A { function __construct(public $n) {} function __toString() { return "abc"; } function __destruct() { echo "~A{$this->n}\n"; } }
var_dump(implode(new A(3), [new A(4), new A(5)]));
var_dump(str_replace(new A(1), new A(2), [new A(5)]));
