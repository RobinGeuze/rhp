<?php
// What a callback's frame lets go of is destructed as the callback returns, and an exception from there is the call's.
class T{function __construct(public $n){} function __destruct(){echo "~$this->n\n";throw new Exception("dt$this->n");}}
class D{function __construct(public $n){} function __destruct(){echo "~$this->n\n";}}
function t($n,$f){echo "--$n\n";try{$f();}catch(Throwable $e){echo get_class($e),':',$e->getMessage(),"\n";unset($e);}}
t('map',fn()=>array_map(function($x){echo "cb$x\n";$t=new T($x);return 1;},[1,2]));
t('usort',function(){$a=[3,2,1];usort($a,function($x,$y){echo "cb\n";$t=new T($x);return $x<=>$y;});});
t('filter',fn()=>array_filter([1,2],function($x){echo "cb$x\n";$t=new T($x);return 1;}));
t('walk',function(){$a=[1,2];array_walk($a,function($x){echo "cb$x\n";$t=new T($x);});});
t('reduce',fn()=>array_reduce([1,2],function($c,$x){echo "cb$x\n";$t=new T($x);}));
t('preg',fn()=>preg_replace_callback('/./',function($m){echo "cb$m[0]\n";$t=new T($m[0]);return 'x';},'ab'));
t('cuf',fn()=>[call_user_func(function(){$t=new T(1);}),print("no\n")]);
t('iter',fn()=>iterator_apply($i=new ArrayIterator([1,2]),function(){echo "cb\n";$t=new T(1);return true;}));
t('map D',fn()=>array_map(function($x){echo "cb$x\n";$t=new D($x);return 1;},[1,2]));
t('map ret',fn()=>array_map(function($x){echo "cb$x\n";return new D($x);},[1,2]));
t('udiff',fn()=>array_udiff([1,2],[3],function($x,$y){echo "cb\n";$t=new T($x);return $x<=>$y;}));
t('refl',fn()=>[(new ReflectionFunction(function(){$t=new T(1);}))->invoke(),print("no\n")]);
class I implements IteratorAggregate{function getIterator():Iterator{$t=new T('gi');return new ArrayIterator([1]);}}
t('ita',fn()=>iterator_to_array(new I));
class C implements Countable{function count():int{$t=new T('c');return 1;}}
t('count',fn()=>[count(new C),print("no\n")]);
t('handler',function(){set_error_handler(function(){$t=new T('eh');});try{echo $u;echo "no\n";}finally{restore_error_handler();}});
t('handler2',function(){set_error_handler(function(){$t=new T('eh');});try{$x=[trigger_error('x'),print("no\n")];}finally{restore_error_handler();}});
