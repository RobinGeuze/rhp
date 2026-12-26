<?php
// When php frees the arguments of a call, its frame and its unused result,
// and the object handles in the order they come back.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n}#",spl_object_id($this)," "; }}
class H{ public $p; function set($x){ $this->p=$x; return $this; } function m($x){ return 1; } function n($x){} function o($x){ $l=new D('l'); return new D('r');} function __call($n,$a){ return $a[0]; } function __invoke($x){ return new D('i'); }}
class M{ function __call($n,$a){ return $a[0]; } }
class N{ function __call($n,$a){ return 1; } }
class O{ function foo($a){ return $a[0]; } }
class P{ function foo($a){ $x=$a[0]; return $x; } }
// The handles the next objects get: the last freed first.
function ids() { $a = []; for ($i = 0; $i < 6; $i++) $a[] = new stdClass; echo '['; foreach ($a as $o) echo spl_object_id($o), ' '; echo "]\n"; }
function c0(){ (new H)->set(new D('a')); ids(); } c0();
function c1(){ (new H)->m(new D('a')); ids(); } c1();
function c2(){ (new H)->n(new D('a')); ids(); } c2();
function c3(){ (new H)->o(new D('a')); ids(); } c3();
function c4(){ (new H)->foo(new D('a')); ids(); } c4();
function c5(){ (new H)(new D('a')); ids(); } c5();
function c6(){ (function($x){ return new D('i'); })(new D('a')); ids(); } c6();
function c7(){ $f=function($x){ return new D('i'); }; $f(new D('a')); ids(); } c7();
function c8(){ $f='v'; $f(new D('a')); ids(); } c8(); function v($x){ return new D('i'); }
function c9(){ echo is_array(new ArrayObject([new D('a')]))?1:2; ids(); } c9();
function c10(){ echo is_array(new ArrayObject([]))?1:2; ids(); } c10();
function c11(){ $g=(function(){ $y=yield; echo 'Y'; $y=null; yield 2; })(); $g->current(); $g->send(new D('a')); echo 'k';$g=null; ids(); } c11();
function c12(){ $g=(function(){ yield 2; })(); $g->current(); $g=null; ids(); } c12();
function c13(){ $o=new D('q'); $g=(function(){ yield 2; })(); $g->current(); $g=null; ids(); } c13();
function c14(){ $g=(function(){ $q=new D('q'); yield 2; })(); $g->current(); $g=null; ids(); } c14();
function c15(){ $o=new D('q'); echo match(function(){}) { 1=>1,default=>2}; ids(); } c15();
function c16(){ (new M)->foo(new D('a')); ids(); } c16();
function c17(){ (new N)->foo(new D('a')); ids(); } c17();
function c18(){ (new O)->foo([new D('a')]); ids(); } c18();
function c19(){ $x=(new O)->foo([new D('a')]); $x=null; ids(); } c19();
function c20(){ (new P)->foo([new D('a')]); ids(); } c20();
function c21(){ $m=new M; $m->foo(new D('a')); ids(); } c21();
// A static method called on an object that nothing else holds: that goes
// before the call.
class St {
    function __destruct() { echo '~St '; }
    static function s($x = 0) { echo 's '; }
}
(new St)->s(); echo "\n";
(new St)->s(1); echo "\n";
$st = new St; $st->s(); echo "\n"; $st = null; echo "\n";
