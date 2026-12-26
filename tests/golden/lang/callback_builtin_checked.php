<?php
// A builtin function as a callback is a call of its own, also below a method
// of an internal class: argument checks, deprecations and a trace frame.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
set_error_handler(function($n,$m){ echo "[$n] $m\n"; return true; });
function t($f){ try { var_dump($f()); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n",str_replace(__DIR__.'/','',$e->getTraceAsString()),"\n"; } }
$db = new SQLite3(':memory:');
$db->createFunction('ff','intdiv');
$db->createFunction('sl','strlen');
$db->createFunction('cf','chr');
$db->createFunction('nf','number_format');
t(fn()=>$db->querySingle("SELECT ff('x',2)"));
t(fn()=>$db->querySingle("SELECT ff(7,2)"));
t(fn()=>$db->querySingle("SELECT ff(7,0)"));
t(fn()=>$db->querySingle("SELECT ff(7)"));
t(fn()=>$db->querySingle("SELECT sl(NULL)"));
t(fn()=>$db->querySingle("SELECT cf(65.5)"));
t(fn()=>$db->querySingle("SELECT nf('a')"));
$p = new PDO('sqlite::memory:');
$p->sqliteCreateFunction('ff','intdiv');
$p->sqliteCreateFunction('sl','strlen');
t(fn()=>$p->query("SELECT ff('x',2)")->fetchColumn());
t(fn()=>$p->query("SELECT sl(NULL)")->fetchColumn());
t(fn()=>$p->query("SELECT ff(1,0)")->fetchColumn());
$p->exec("create table t(a,b); insert into t values('x',2),(null,3)");
t(fn()=>$p->query("SELECT * from t")->fetchAll(PDO::FETCH_FUNC,'intdiv'));
t(fn()=>$p->query("SELECT * from t")->fetchAll(PDO::FETCH_FUNC,'str_repeat'));
t(fn()=>iterator_to_array(new CallbackFilterIterator(new ArrayIterator([1,'x']),'strlen')));
t(fn()=>iterator_to_array(new CallbackFilterIterator(new ArrayIterator([1,2]),'is_int')));
t(fn()=>iterator_apply(new ArrayIterator([1,2]),'intdiv',['x',1]));
$a=new ArrayObject([3,1,'x']);
t(fn()=>$a->uasort('intdiv'));
t(fn()=>$a->uksort('strncmp'));
t(fn()=>array_map('intdiv',['x'],[1]));
t(fn()=>usort($GLOBALS['zz'],'intdiv'));
t(fn()=>(new ReflectionFunction('intdiv'))->invoke('x',1));
t(fn()=>(new ReflectionFunction('strlen'))->invokeArgs([null]));
class Q extends SplHeap { function compare($a,$b):int { return intdiv($a,$b);} }
t(function(){ $h=new Q; $h->insert('x'); $h->insert('y'); });
t(fn()=>iterator_to_array(new RegexIterator(new ArrayIterator(['a']),'/a/')));
t(function(){ $x=(new ReflectionClass('ArrayObject'))->newLazyProxy('intdiv'); });
spl_autoload_register('intdiv');
t(fn()=>class_exists('Foo'));
