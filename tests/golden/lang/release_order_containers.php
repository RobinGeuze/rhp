<?php
// What containers, generators, fibers and loops hold goes one after the other,
// each with its own contents, and their handles behind them.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n}#",spl_object_id($this)," "; }}
class H{ public $p;  function __call($n,$a){ return 1; } function __get($n){ return new D('g'); } static function __callStatic($n,$a){ return $a[0]; } function __set($n,$v){} function __toString(){ return 's'; } }
class A implements ArrayAccess,IteratorAggregate{ public $x=[]; function offsetGet($k):mixed{ return new D('og'); } function offsetSet($k,$v):void{ } function offsetExists($k):bool{ return true; } function offsetUnset($k):void{} function getIterator():Iterator{ return new ArrayIterator([new D('e1'),new D('e2')]); } }
class M{ public $a; function __construct($a=[], $f=0){ $this->a=$a; } }
class N{ public $a; function __construct($a=[], int $f=0){ if(!func_num_args()) return; $this->a=$a; } }
// The handles the next objects get: the last freed first.
function ids() { $a = []; for ($i = 0; $i < 6; $i++) $a[] = new stdClass; echo '['; foreach ($a as $o) echo spl_object_id($o), ' '; echo "]\n"; }
function c0(){ $x=new ArrayObject([new D('a')]); $x=null; ids(); } c0();
function c1(){ $x=new ArrayObject([]); $x=null; ids(); } c1();
function c2(){ $x=new SplObjectStorage(); $x[new D('a')]=new D('b'); $x=null; ids(); } c2();
function c3(){ $x=new SplFixedArray(2); $x[0]=new D('b'); $x[1]=new D('c'); $x=null; ids(); } c3();
function c4(){ $x=new SplQueue(); $x[]=new D('b'); $x[]=new D('c'); $x=null; ids(); } c4();
function c5(){ $x=new WeakMap(); $k=new D('k'); $x[$k]=new D('b'); $k=null; ids(); } c5();
function c6(){ $x=new WeakMap(); $k=new D('k'); $x[$k]=new D('b'); $x=null; ids(); } c6();
function c7(){ (new H)->foo(new D('a')); ids(); } c7();
function c8(){ (new H)->foo(); ids(); } c8();
function c9(){ H::foo(new D('a')); ids(); } c9();
function c10(){ (new H)->zz; ids(); } c10();
function c12(){ echo (new H).'x';ids(); } c12();
function c15(){ foreach(new A as $v){ echo 'B '; } ids(); } c15();
function c16(){ foreach(new A as $v){ echo 'B '; break; } ids(); } c16();
function c18(){ $o=new D('q'); echo match(function(){}) { default=>2}; ids(); } c18();
function c19(){ $o=new D('q'); echo match(new H) { 1=>1,default=>2}; ids(); } c19();
function c21(){ $o=new D('q'); if(function(){}) ids(); } c21();
function c22(){ $o=new D('q'); $x=[function(){}, new H, new D('r')]; $x=null; ids(); } c22();
function c23(){ $o=new D('q'); $x=function() use($o){}; $o=null; $x=null; ids(); } c23();
function c24(){ try { (function($a){ $l=new D('l'); throw new Exception('x'); })(new D('a')); } catch(Exception $e){ echo 'C '; $e=null; } ids(); } c24();
function c26(){ $r=(function(){ try { yield new D('v'); yield 2; } finally { echo 'F '; } })(); foreach($r as $x){ $x=null; echo 'b '; break; } $r=null; ids(); } c26();
function c27(){ $r=(function(){ yield new D('v'); })(); foreach($r as $x){ $x=null; echo 'b '; } echo 'after '; $r=null; ids(); } c27();
function c29(){ $r=(function(){ yield new D('k')=>new D('v'); return new D('rv'); })(); $r->next(); echo 'a '; $r->next(); echo 'after '; $r=null; ids(); } c29();
function c30(){ $r=(function(){ $l=new D('l'); yield from [new D('x'),new D('y')]; })(); $r->next(); echo 'a '; $r=null; ids(); } c30();
function c31(){ $r=(function(...$a){ $l=new D('l'); yield [new D('t'), yield 1]; })(new D('p')); $r->current(); echo 'a '; $r=null; ids(); } c31();
function c32(){ $r=(function($a){ $l=new D('l'); yield [new D('t'), yield 1]; })(new D('p'), new D('ex')); $r->current(); echo 'a '; $r=null; ids(); } c32();
function c33(){ $f=new Fiber(function($a){ $l=new D('l'); Fiber::suspend(new D('s')); }); $f->start(new D('a')); echo 'S '; $f=null; ids(); } c33();
function c34(){ $f=new Fiber(function($a){ $l=new D('l'); $a=Fiber::suspend(new D('s')); echo 'R '; return new D('ret'); }); $f->start(new D('a')); echo 'S '; $f->resume(new D('in')); echo 'E '; $f=null; ids(); } c34();
function c35(){ echo is_array(new M([new D('a')]));ids(); } c35();
function c36(){ echo is_array(new N([new D('a')]));ids(); } c36();
function c37(){ echo is_array(new SplFixedArray(1));ids(); } c37();
function c38(){ echo is_array(new ArrayIterator([new D('a')]));ids(); } c38();
function c39(){ echo is_array(new CachingIterator(new ArrayIterator([new D('a')])));ids(); } c39();
function c40(){ echo is_array(new Exception('a',1,new Exception('b')));ids(); } c40();
function c41(){ $x=new ArrayObject([new D('a')]); $y=[1,$x]; $x=null; echo 'k'; $y=null; ids(); } c41();
