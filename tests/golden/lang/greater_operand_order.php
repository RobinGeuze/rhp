<?php
// `a > b` is `b < a` to php: b is read, and freed, first.
class D { public $n; function __construct($n){$this->n=$n;} function __destruct(){echo "~$this->n\n";} }
function d($n){ return new D($n); }
function f(){ foreach ([fn()=>$a>$b, fn()=>$a<$b, fn()=>$a>=$b, fn()=>$a<=$b, fn()=>$a<=>$b, fn()=>$a==$b, fn()=>$a!==$b,
 fn()=>d('a')>d('b'),fn()=>d('a')>=d('b'),fn()=>d('a')<d('b'),fn()=>d('a')<=d('b'),fn()=>d('a')<=>d('b'),fn()=>d('a')==d('b'),fn()=>d('a')!=d('b'),fn()=>d('a')===d('b'),fn()=>d('a')!==d('b'),fn()=>[d('a')]>[d('b')], fn()=>d('a')>null, fn()=>1>=d('b')] as $i=>$f) { echo "-- $i\n"; var_dump(@$f()); $f(); } }
set_error_handler(function($n,$m){ echo "W $m\n"; return true; });
f();
