<?php
// The callee is looked up before the arguments; the callback of call_user_func() goes after them.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class D{public $p;function __construct(public $n,$p=null){$this->p=$p;}function __destruct(){echo "~",$this->n,"\n";}function m(...$a){return $a[0]??null;}function b(){echo "body\n";}function __invoke(){echo "inv\n";}static function s(){echo "s\n";}}
class T extends D{function __destruct(){parent::__destruct();throw new Exception("dt");}}
function say($x){echo "say $x\n";return $x;}
function nop(...$a){echo "nop\n";}
function t($n,$f){echo "--$n\n";try{$f();}catch(Throwable $e){echo get_class($e),": ",$e->getMessage(),"\n";}}
t('int method',function(){(1)->m(say(1));});
t('null method',function(){$x=null;$x->m(say(1));});
t('undef method',function(){$x=new D('x');$x->nope(say(1));});
t('undef var method',function(){$x->m(say(1));});
t('undef static',function(){D::nope(say(1));});
t('undef class',function(){Nope::nope(say(1));});
t('new undef',function(){new Nope(say(1));});
t('abstract',function(){new Iterator(say(1));});
t('dyn undef',function(){$f='nope';$f(say(1));});
t('dyn arr',function(){$f=['D','nope'];$f(say(1));});
t('dyn int',function(){$f=5;$f(say(1));});
t('dyn meth name',function(){$x=new D('x');$f=5;$x->$f(say(1));});
t('private',function(){$x=new class{private function z(){}};$x->z(say(1));});
t('cuf this/arg',function(){call_user_func([new D('this'),'m'],new D('arg'));});
t('cufa this/arg',function(){call_user_func_array([new D('this'),'m'],[new D('arg')]);});
t('cuf as arg',function(){nop(call_user_func([new D('this'),'b']));});
t('cufa as arg',function(){nop(call_user_func_array([new D('this'),'b'],[]));});
t('cufa T as arg',function(){nop(call_user_func_array([new T('this'),'b'],[]));});
t('cuf T as arg',function(){nop(call_user_func([new T('this'),'b']));});
t('cuf inv T as arg',function(){nop(call_user_func(new T('this')));});
t('dyn T as arg',function(){nop([new T('this'),'b']());});
t('dyn inv T as arg',function(){nop((new T('this'))());});
t('cufa assign',function(){$a=[call_user_func_array([new T('this'),'b'],[]),say('next')];});
t('cufa switch',function(){switch(call_user_func_array([new D('this'),'b'],[])){case null:say('case');}});
t('cufa echo',function(){echo call_user_func_array([new D('this'),'b'],[]),"x\n";});
t('cufa concat',function(){$x=call_user_func_array([new D('this'),'b'],[]).say('r');});
t('cufa if',function(){if(!call_user_func_array([new D('this'),'b'],[]))say('r');});
t('cufa ret',function(){$x=(function(){return call_user_func_array([new D('this'),'b'],[]);})();say('r');});
t('cufa badarg',function(){call_user_func_array(new T('this'),5);});
t('cufa 1 arg',function(){call_user_func_array(new D('this'));});
t('switch cufa',function(){switch(1){case call_user_func_array([new T('this'),'m'],[]):say('no');}});
t('array_reduce',function(){array_reduce([1,new D('i')],fn()=>new D('u'));say('after');});
