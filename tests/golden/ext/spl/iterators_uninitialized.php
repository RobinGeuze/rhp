<?php
function t($n,$f){ echo "-- $n\n"; try { $r=$f(); if ($r!==null) var_dump($r); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
foreach (['IteratorIterator'=>[new ArrayIterator([1])],'FilterIterator'=>[new ArrayIterator([1])],'CallbackFilterIterator'=>[new ArrayIterator([1]),'strlen'],'LimitIterator'=>[new ArrayIterator([1])],'CachingIterator'=>[new ArrayIterator([1])],'NoRewindIterator'=>[new ArrayIterator([1])],'InfiniteIterator'=>[new ArrayIterator([1])],'RegexIterator'=>[new ArrayIterator([1]),'/a/'],'AppendIterator'=>[],'RecursiveCachingIterator'=>[new RecursiveArrayIterator([1])],'RecursiveRegexIterator'=>[new RecursiveArrayIterator([1]),'/a/'],'ParentIterator'=>[new RecursiveArrayIterator([1])],'RecursiveCallbackFilterIterator'=>[new RecursiveArrayIterator([1]),'strlen'],'RecursiveIteratorIterator'=>[new RecursiveArrayIterator([1])],'RecursiveTreeIterator'=>[new RecursiveArrayIterator([1])]] as $c=>$args) {
 $acc=$c==='FilterIterator'?'function accept():bool{return true;}':'';
 eval("class U$c extends $c { function __construct(){}  $acc }");
 echo "==== $c\n"; $u=new ("U$c");
 foreach ((new ReflectionClass($c))->getMethods() as $m) { if ($m->isConstructor()||$m->isAbstract()) continue; $n=$m->name;
  $a=match($n){'append'=>[new ArrayIterator([1])],'offsetGet','offsetExists','offsetUnset'=>['a'],'offsetSet'=>['a',1],'seek','setMode','setFlags','setPregFlags','setMaxDepth'=>[1],'setPostfix'=>['x'],'setPrefixPart'=>[1,'x'],'__call'=>['foo',[]],default=>[]};
  t($n,fn()=>$u->$n(...$a)); }
 t('foreach',function() use($u){ foreach($u as $x) var_dump($x); });
 t('twice',function() use($c,$args){ if ($c==='FilterIterator') { return; } $u=new $c(...$args); $u->__construct(...$args); });
}
