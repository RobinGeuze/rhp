<?php
// An object that a local's object and another local hold goes with the last of them.
class D { public $p; function __construct(public $n=0,public $o=null){} function __destruct(){echo "~",$this->n,"#",spl_object_id($this),"\n";if($this->n=='T')throw new Exception('t');} function self(){return $this;}}
function a(){ $o=new D('o'); $arr=[new D('a')]; return new D('T',$arr[0]); }
function a2(){ $o=new D('o'); $arr=[new D('a')]; return new D('t',$arr[0]); }
function b(){ $o=new D('o'); $arr=[new D('a')]; return (new D('T',$arr[0]))->self(); }
function c(){ $o=new D('o'); $arr=[new D('a')]; return 1; }
function d(){ $o=new D('o'); $arr=[new D('a')]; return new D('T'); }
function e(){ $o=new D('o'); $arr=new D('a'); return new D('T'); }
function f(){ $o=new D('o'); $arr=new D('T'); $z=new D('z',$o); return 5; }
foreach(['a','a2','b','c','d','e','f'] as $f){echo "-$f\n";try{$f();}catch(Exception $e){echo "c\n";unset($e);}}
function g(){ $o=new D('o'); $x=new D('x'); $e=new D('e'); $o->p=$e; }
function h(){ $o=new D('o'); $o->p=[]; $a=[new D('x')]; $o->p[]=$a[]=new D('e'); }
foreach(['g','h'] as $f){echo "-$f\n";$f();}
