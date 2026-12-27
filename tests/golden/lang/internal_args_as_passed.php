<?php
// Methods of internal classes take null for string|int (deprecated), convert
// their arguments in order, and a trace shows an int, float or bool argument
// as it was passed.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
set_error_handler(function($n,$m){ echo "[$n] $m\n"; return true; });
function t($f){ try { var_dump($f()); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n",str_replace(__DIR__.'/','',$e->getTraceAsString()),"\n"; } }
$db = new SQLite3(':memory:');
$s=$db->prepare('select ?1');
t(fn()=>$s->bindValue(null,1));
t(fn()=>$s->bindParam(null,$x));
t(fn()=>$s->bindValue(1.5,1));
t(fn()=>$s->bindValue([],1));
t(fn()=>$s->bindValue(new stdClass,1));
t(fn()=>$s->bindValue(true,1));
$p = new PDO('sqlite::memory:');
$q=$p->prepare('select ? as a');
t(fn()=>$q->bindColumn(null,$x));
t(fn()=>$q->bindColumn(1.5,$x));
t(fn()=>$q->bindValue(null,$x));
t(fn()=>$q->bindParam(null,$x));
t(fn()=>$q->bindValue(1.5,3));
t(fn()=>$q->bindValue(NAN,3));
$d=new DOMDocument; 
t(fn()=>$d->append(null));
t(fn()=>(new ReflectionProperty(null,'a')));
t(fn()=>(new ReflectionMethod(null,null)));
t(fn()=>(new ReflectionParameter(null,null)));
t(fn()=>(new ReflectionParameter('strlen',null)));
t(fn()=>(new ArrayObject(null)));
t(fn()=>(new SplObjectStorage)->setInfo(null));
t(fn()=>(new NumberFormatter('en',1))->format(null));
t(fn()=>(new NumberFormatter('en',1))->setAttribute(1,null));

class S { public $n; function __construct($n='s'){$this->n=$n;} function __toString(){ echo "ts{$this->n}\n"; if ($this->n=='t') throw new Exception('T'); return $this->n; } }
if (0) { function t2($f){ try { var_dump($f()); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n",str_replace(__DIR__.'/','',$e->getTraceAsString()),"\n"; } } }
function f(int $a, string $b, string ...$c){ return [$a,$b,$c]; }
function g(string $b, int $a){}
function r(string &$x){}
t(fn()=>f('x',new S));
t(fn()=>g(new S,'x'));
t(fn()=>g(new S('t'),'x'));
t(fn()=>f(1,new S,new S('b'),new S('t')));
t(fn()=>f(1,new S,new S('b')));
t(fn()=>array_map('g',[new S('t')],[1]));
t(function(){$x=new S; r($x); var_dump($x);});
t(function(){$x=new S('t'); r($x);});
t(fn()=>(new ArrayIterator([1]))->seek("7"));
t(fn()=>(new ArrayIterator([1]))->seek(7.0));
t(fn()=>(new ArrayIterator([1]))->seek(true));
t(fn()=>(new SplFixedArray(1))->setSize("-7"));
t(fn()=>new SplFixedArray("-7"));
t(fn()=>new DateTime(new S('t')));
t(fn()=>new DateTime(new S('nope')));
t(fn()=>new Exception(new S('a'),'x'));
t(fn()=>(new XMLWriter)->openUri(new S('')));
t(fn()=>new LimitIterator(new ArrayIterator([]),'-1'));
