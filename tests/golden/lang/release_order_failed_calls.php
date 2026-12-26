<?php
// The method is looked up before the arguments run; what a call that fails lets go of, and in which order.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class D{public $p;function __construct(public $n){} function __destruct(){echo "~$this->n\n";}function need($x){}function __get($k){echo "get $k\n";return new D($k);} static function st(int $x){} function __call($n,$a){echo "call $n\n";}}
class E1{private function priv(){} protected static function ps(){} function inst(){} function in(){ self::inst(say(1)); self::nope(say(2)); }}
function say($x){echo "say $x\n";return $x;}
function t($n,$f){echo "--$n\n";try{$f();}catch(Throwable $e){echo get_class($e),':',$e->getMessage(),"\n";unset($e);}}
t('args',function(){$l=new D('l');(new D('t'))->need(...[]);});
t('named',function(){$l=new D('l');(new D('t'))->need(y:say(1));});
t('magic',function(){(new D('t'))->foo(say(1));});
t('null',function(){$x=null;$x->foo(...[say(1)]);});
t('priv',function(){(new E1)->priv(say(1));});
t('ps',function(){E1::ps(say(1));});
t('inst',function(){E1::inst(say(1));});
t('in',function(){(new E1)->in();});
t('dyn',function(){$m='nope';(new E1)->$m(say(1));});
t('dynst',function(){$m='nope';E1::$m(say(1));});
t('dynst2',function(){$m='nope';E1::$m(x:say(1));});
t('abs',function(){Iterator::next(say(1));});
t('parent',function(){(new class extends E1{function z(){parent::nope(say(1));}})->z();});
t('ctor',function(){(new class extends E1{function __construct(){parent::__construct(say(1));}});});
t('clo',function(){(function(){})->nope(say(1));});
t('clo2',function(){(function($x){echo "in $x\n";})->__invoke(say(1));});
t('gen',function(){$g=(function(){echo yield;})();$g->current();$g->send(say(1));$g->nope(say(2));});
t('nullsafe',function(){$x=null;var_dump($x?->foo(say(1)));});
t('undef',function(){$x->foo(say(1));});
t('auto',function(){spl_autoload_register(function($c){echo "load $c\n";});Nope::foo(say(1));});
enum En:int{case A=1;}
t('enum',function(){var_dump(En::from(say(1)));var_dump(En::tryFrom(say(2)));En::nope(say(3));});
for($i=0;$i<3;$i++){t('loop',function()use($i){[new D('x'),new E1,new D('z')][$i]->need(say($i));});}
trait Tr{static function s($x){echo "s$x\n";}} t('trait',function(){Tr::s(say(1));});
