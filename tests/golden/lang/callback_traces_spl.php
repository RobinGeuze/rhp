<?php
// Traces of callbacks run by ArrayObject, iterator_apply(), SQLite3 and
// Reflection; iterator_apply() stops at a result that is not true.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
error_reporting(E_ALL & ~E_DEPRECATED);
function t($f){ try { var_dump($f()); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n",str_replace(__DIR__.'/','',$e->getTraceAsString()),"\n"; } }
function thr(...$a){ throw new Exception('E'.count($a)); }
class S { function __toString(){ throw new Exception('S'); } }
foreach (['ArrayObject','ArrayIterator'] as $c) {
$a=new $c([3,1,'x']);
t(fn()=>$a->uasort('thr'));
t(fn()=>$a->uasort(fn($a,$b)=>thr()));
t(fn()=>$a->uasort('nope'));
t(fn()=>$a->uasort(null));
t(fn()=>$a->uasort(fn($x,$y)=>strcmp($x,$y)));
$b=new $c([new S,'b',new S]);
t(fn()=>$b->asort());
t(fn()=>$b->asort(99));
t(fn()=>$b->natsort());
t(fn()=>$b->natcasesort());
class_exists('Sub'.$c) || eval("class Sub$c extends $c { function uasort(\$c): true { return parent::uasort(\$c); } }");
$z='Sub'.$c; $z=new $z([2,1]); t(fn()=>$z->uasort('thr')); t(fn()=>$z->uasort('strcmp'));
var_dump($z);
}
t(fn()=>iterator_apply(new ArrayIterator([1,2]),'thr',[1]));
t(fn()=>iterator_apply(new ArrayIterator([1,2]),'array_map',['thr',[1]]));
t(fn()=>iterator_apply(new ArrayIterator([1,2]),['ArrayIterator','x'],[1]));
class H extends SplMinHeap { function compare($a,$b):int { return array_sum(array_map('thr',[$a])); } }
t(function(){ $h=new H; $h->insert(1); $h->insert(2); });
t(fn()=>preg_replace_callback('/a/','intdiv','a'));
$db=new SQLite3(':memory:'); $db->createFunction('am',fn($x)=>array_map('intdiv',[$x],[1])[0]);
t(fn()=>$db->querySingle("select am('x')"));
$db->createFunction('am2','array_map');
t(fn()=>$db->querySingle("select am2('thr','x')"));
$db->createAggregate('ag','max','min');
t(fn()=>$db->querySingle("select ag(1)"));
$db->createCollation('cc','strncmp');
t(fn()=>$db->querySingle("select 'a' = 'b' collate cc"));
$db->createCollation('cd','strcmp');
t(fn()=>$db->querySingle("select 'a' < 'b' collate cd"));
$db->setAuthorizer('strlen');
t(fn()=>$db->querySingle("select 1"));
$g=(function(){ yield 1; })();
t(fn()=>iterator_to_array(new CallbackFilterIterator($g,'thr')));
t(fn()=>(new ReflectionMethod('ArrayObject','count'))->invoke(new ArrayObject([1]),2));
t(fn()=>(new ReflectionMethod('Closure','__invoke'))->invoke(strlen(...),[]));
t(fn()=>(new ReflectionFunction('array_map'))->invoke('thr',[1]));
t(fn()=>(new ReflectionFunction('debug_print_backtrace'))->invoke());
t(fn()=>iterator_apply(new ArrayIterator([1]),'debug_print_backtrace'));
t(fn()=>iterator_apply(new ArrayIterator([1]),'func_get_args'));
t(fn()=>iterator_apply(new ArrayIterator([1]),'trigger_error',['hey',512]));
t(fn()=>iterator_apply(new ArrayIterator([1,2]),'abs',[0]));
t(fn()=>iterator_apply(new ArrayIterator([1,2]),fn()=>null));
t(fn()=>iterator_apply(new ArrayIterator([1,2]),fn()=>1));
t(fn()=>array_map([new ArrayObject([1]),'count'],[2]));
t(fn()=>call_user_func([new ArrayObject([1]),'offsetGet']));
