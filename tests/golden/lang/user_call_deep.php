<?php
// Callbacks of callbacks, as deep as memory allows.
ini_set('memory_limit','2G');
function f($n){ return $n ? call_user_func('f',$n-1) : 'done'; }
echo f(1000),"\n"; echo f(80000),"\n"; echo f(300000),"\n";
class A{ function m($n){ return $n ? call_user_func([$this,'m'],$n-1) : 'done'; } static function s($n){ return $n ? call_user_func_array('A::s',[$n-1]) : 'done'; } function __call($n,$a){ return $a[0] ? call_user_func([$this,'zz'],$a[0]-1) : 'done'; } }
echo (new A)->m(300000),"\n"; echo A::s(300000),"\n";
$g=function($n) use(&$g){ return $n ? call_user_func($g,$n-1) : 'done'; }; echo $g(300000),"\n";

class A2{ function __invoke($n){ return $n ? call_user_func($this,$n-1) : 'done'; } static function s($n){ return $n ? call_user_func_array('A2::s',[$n-1]) : 'done'; } function i($n){ return self::s($n); } }
echo (new A2)(300000),"\n"; echo A2::s(300000),"\n"; echo (new A2)->i(300000),"\n";
