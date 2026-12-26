<?php
// The same with arguments that run code, inherited methods and errors.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{public $n; function __construct($n=0){$this->n=$n;} static function s(...$a){echo static::class," s\n"; return new D('r');} function i(...$a){echo "i\n";} static function mk($n){return new static($n);} function cb($m){return [$this,$m];}
 function in(){ call_user_func([new E('ine'),'s']); [new E('inf'),'s'](); } static private function p(){echo "p\n";} function q(){ call_user_func([new D('pq'),'p']); }
 function __destruct(){echo "d{$this->n}\n";} static function __callStatic($n,$a){echo "cs $n\n";} }
class E extends D{} class T{ function __destruct(){ throw new Exception('dt'); } static function s(){echo "T::s\n";} }
function g($x){echo "g$x\n"; return $x;}
$c=[
fn()=>call_user_func([D::mk(1),'s'],g(1)), fn()=>call_user_func([new E(2),'s']), fn()=>call_user_func((new D(3))->cb('s'),g(3)), fn()=>call_user_func((new D(4))->cb('i'),g(4)),
fn()=>(new D(5))->cb('s')(g(5)), fn()=>(new D(6))->cb('i')(g(6)), fn()=>[new D(7),'s'](g(7)), fn()=>[new D(8),'s'](...[1,g(8)]), fn()=>(new E(9))->in(), fn()=>(new D(10))->q(),
fn()=>call_user_func([new T,'s'],g(11)), fn()=>[new T,'s'](g(12)), fn()=>call_user_func_array([new D(13),'s'],[g(13)]), fn()=>call_user_func_array([new D(14),'s'],array_slice([new D('a'),new D('b')],1,1)),
fn()=>call_user_func([new D(15),'nope'],g(15)), fn()=>call_user_func([new D(16),'S']), fn()=>call_user_func([$o=new D(17),'s']), fn()=>call_user_func([new D(18),'parent::s']),
fn()=>call_user_func_array('sort',array_slice([[new D(19)],[new D(20)]],0,1)), fn()=>call_user_func_array('array_multisort',array_slice([[2,1],[1]],0,1)), fn()=>call_user_func_array('nofn',array_slice([new D(21)],0,1)),
];
foreach($c as $i=>$f){ echo "#$i\n"; try{ $f(); }catch(Throwable $e){echo get_class($e),' ',$e->getMessage(),"\n"; foreach($e->getTrace() as $t) echo '  ',$t['class']??'',$t['function'],"\n";} unset($e); }
