<?php
// What a write or read that throws lets go of.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class D{public $p;public readonly int $r;public int $i=1;function __construct(public $n){} function __destruct(){echo "~$this->n\n";}}
function t($n,$f){echo "--$n\n";try{$f();}catch(Throwable $e){echo get_class($e),"\n";unset($e);}}
t('dim',function(){$a=[];$a[new D('k')]=new D('v');});
t('dim2',function(){$l=new D('l');$a=[];$a[1][new D('k')]=new D('v');});
t('dim try',function(){$a=[];try{$a[new D('k')]=new D('v');}finally{echo "f\n";}});
t('prop',function(){$l=new D('l');$l->i=new D('v');});
t('propdim',function(){$o=new D('l');$o->p[new D('k')]=new D('v');});
t('str',function(){$s='abc';$s[new D('k')]=new D('v');});
t('int',function(){$s=1;$s[new D('k')]=new D('v');});
t('op',function(){$a=[1];$a[new D('k')].=new D('v');});
t('op2',function(){$a=[1];$a[0].=new D('v');});
t('lit',function(){$x=[new D('k')=>new D('v')];});
t('lit2',function(){$x=[new D('a'),new D('k')=>new D('v'),new D('z')];});
t('read',function(){$x=[1];$x[new D('k')];});
t('readtmp',function(){$x=[new D('e')][new D('k')];});
t('isset',function(){$x=[1];var_dump(isset($x[new D('k')]));});
t('unset',function(){$x=[1];unset($x[new D('k')]);});
t('static',function(){A::$x=new D('v');});
class A{public static int $x=1;}
