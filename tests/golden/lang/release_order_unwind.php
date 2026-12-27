<?php
// Frames that an exception leaves, and extra arguments.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n}#",spl_object_id($this)," "; }}
class X{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n}#",spl_object_id($this)," "; throw new Exception($this->n); }}
class M{ function boom(){ $l=new D('l'); throw new Exception('m'); } function b2(...$a){ $l=new D('l'); $k=new D('k'); throw new Exception('m'); } function __destruct(){ echo '~M '; } }
function ch($e){ for(;$e;$e=$e->getPrevious()) echo get_class($e),':',$e->getMessage(),' '; echo spl_object_id(new stdClass),"\n"; }
// The handles the next objects get: the last freed first.
function ids() { $a = []; for ($i = 0; $i < 6; $i++) $a[] = new stdClass; echo '['; foreach ($a as $o) echo spl_object_id($o), ' '; echo "]\n"; }
function c0(){ try{ (new M)->boom(); } catch(Exception $e){ ch($e); } } c0();
function c1(){ try{ (new M)->b2(new D('p'),new D('q')); } catch(Exception $e){ ch($e); } } c1();
function c2(){ try{ (function(){ $a=new X('a'); $b=new X('b'); throw new Error('z'); })(); } catch(Throwable $e){ ch($e); } } c2();
function c3(){ try{ (function(){ $a=new X('a'); $b=new X('b'); })(); } catch(Throwable $e){ ch($e); } } c3();
function c4(){ try { (function($p){ $a=new D('a'); $b=[new D('t'), throw new Exception('x')]; })(new D('v1'),new D('v2')); } catch(Exception $e) { ch($e); } } c4();
function c5(){ (function(...$v){ $a=new D('a'); })(new D('v1'),new D('v2')); } c5();
function c6(){ (function($p){ $a=new D('a'); })(new D('v1'),new D('v2')); } c6();
function c7(){ (function(...$v){ $v=null; $a=new D('a'); echo '- '; })(new D('v1'),new D('v2')); } c7();
function c8(){ (function(...$v){ $a=new D('a'); echo '- '; })(new D('v1'),x:new D('v2')); } c8();
function c9(){ (function(...$v){ $v=null; $a=new D('a'); echo '- '; })(new D('v1'),x:new D('v2')); } c9();
function c10(){ array_map(function($x){ $l=new D('l'); return $x; }, [new D('1'),new D('2')]); echo '|'; } c10();
function c11(){ usort($GLOBALS['arr'], function($x,$y){ $l=new D('l'); return 0; }); echo '|'; } $GLOBALS['arr']=[new D('1'),new D('2')]; c11();
