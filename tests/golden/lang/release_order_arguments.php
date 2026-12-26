<?php
// Named, unpacked, extra and call_user_func() arguments: what holds them last.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){ echo "~{$this->n}#",spl_object_id($this)," "; }}
class M{ function b($a,$b=null){ $l=new D('l'); } function v(...$a){ $l=new D('l'); } static function s($a,$b=null){ $l=new D('l'); } function __call($n,$a){ $l=new D('l'); } static function __callStatic($n,$a){ $l=new D('l'); } }
class C{ public $x; function __construct($a,$b=null){ $l=new D('l'); } }
function fn1($a,$b=null){ $l=new D('l'); } function fv(...$a){ $l=new D('l'); echo '- '; }
// The handles the next objects get: the last freed first.
function ids() { $a = []; for ($i = 0; $i < 6; $i++) $a[] = new stdClass; echo '['; foreach ($a as $o) echo spl_object_id($o), ' '; echo "]\n"; }
function c0(){ (new M)->b(b:new D('b'),a:new D('a')); ids(); } c0();
function c1(){ (new M)->v(new D('b'),a:new D('a')); ids(); } c1();
function c2(){ M::s(b:new D('b'),a:new D('a')); ids(); } c2();
function c3(){ M::zz(b:new D('b'),a:new D('a')); ids(); } c3();
function c4(){ new C(b:new D('b'),a:new D('a')); ids(); } c4();
function c5(){ fn1(b:new D('b'),a:new D('a')); ids(); } c5();
function c6(){ fv(new D('p'),b:new D('b'),a:new D('a')); ids(); } c6();
function c7(){ fv(...[new D('p'),new D('b')]); ids(); } c7();
function c8(){ fn1(...[new D('p'),new D('b')]); ids(); } c8();
function c9(){ call_user_func_array('fv',[new D('p'),'x'=>new D('b')]); ids(); } c9();
function c10(){ call_user_func_array('fn1',[new D('p'),new D('b')]); ids(); } c10();
function c11(){ call_user_func('fn1',new D('p'),new D('b')); ids(); } c11();
function c12(){ call_user_func('fv',new D('p'),b:new D('b')); ids(); } c12();
function c13(){ $f='fn1'; $f(new D('p'),b:new D('b')); ids(); } c13();
function c14(){ $f=[new M,'b']; $f(new D('p'),b:new D('b')); $f=null; ids(); } c14();
function c15(){ [new M,'b'](new D('p'),new D('b')); ids(); } c15();
function c16(){ (fn1(...))(new D('p'),new D('b')); ids(); } c16();
function c17(){ fn1(new D('p'),new D('b'),new D('x'),new D('y')); ids(); } c17();
function c18(){ is_int(new D('p')); var_export(is_int(value:new D('p'))); ids(); } c18();
function c19(){ $r=new ReflectionFunction('fn1'); $r->invoke(new D('p'),new D('b')); $r=null; ids(); } c19();
function c20(){ $r=new ReflectionClass('C'); $r->newInstance(new D('p'),new D('b')); $r=null; ids(); } c20();
function c21(){ array_map('fn1',[new D('p'),new D('q')],[new D('b')]); ids(); } c21();
