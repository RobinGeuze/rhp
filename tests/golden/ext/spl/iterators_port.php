<?php
set_error_handler(function ($n, $m, $f, $l) { echo "$n: $m @$l\n"; return true; });
function t($n,$f){ echo "-- $n\n"; try { $r=$f(); if ($r!==null) var_dump($r); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
class Log implements Iterator { function __construct(public $a,public $n='L'){} private $i=0;
 function current():mixed{ echo "[$this->n c]"; return $this->a[$this->i]; } function key():mixed{ echo "[$this->n k]"; return $this->i; }
 function next():void{ echo "[$this->n n]"; $this->i++; } function valid():bool{ echo "[$this->n v]"; return $this->i<count($this->a); } function rewind():void{ echo "[$this->n r]"; $this->i=0; } }
class Agg implements IteratorAggregate { function __construct(public $i){} function getIterator():Traversable{ return $this->i; } }
t('maxdepth',function(){ $r=new RecursiveIteratorIterator(new RecursiveArrayIterator([1,[2,[3]]])); $r->setMaxDepth(5000000000); var_dump($r->getMaxDepth()); $r->setMaxDepth(-1); var_dump($r->getMaxDepth()); $r->setMaxDepth(1); foreach($r as $v) var_dump($v); $r->setMaxDepth(-5); });
t('rii args',fn()=>new RecursiveIteratorIterator(new stdClass));
t('rii args2',fn()=>new RecursiveIteratorIterator(5));
t('rii args3',fn()=>new RecursiveIteratorIterator(new ArrayIterator([1])));
t('caching',function(){ $c=new CachingIterator(new ArrayIterator(['a'=>1,'b'=>null,'c'=>[1]]),CachingIterator::FULL_CACHE); foreach($c as $k=>$v) { var_dump($c->getFlags(),count($c)); } var_dump($c->getFlags(),isset($c['b']),isset($c['z']),$c['z'],$c['b']); unset($c['a']); $c['q']=4; var_dump($c->getCache()); echo $c; });
t('caching2',function(){ $c=new CachingIterator(new ArrayIterator([[1],2])); foreach($c as $v) echo $c,"\n"; $c->setFlags(0); });
t('caching3',function(){ $c=new CachingIterator(new ArrayIterator([1]),3); });
t('caching4',function(){ $c=new CachingIterator(new ArrayIterator([1]),0x10100); var_dump($c->getFlags(),$c->valid()); $c->setFlags(6); });
t('caching5',function(){ $c=new CachingIterator(new ArrayIterator([1]),8); $c->rewind(); echo $c; });
t('caching6',function(){ $c=new CachingIterator(new ArrayIterator([1])); $c->getCache(); });
t('caching7',function(){ $c=new CachingIterator(new ArrayIterator([1])); $c[[]]; });
t('caching8',function(){ $c=new RecursiveCachingIterator(new ArrayIterator([1])); });
t('caching9',function(){ $c=new RecursiveCachingIterator(new RecursiveArrayIterator([1]),3); });
t('append',function(){ $a=new AppendIterator; $a->append(new Log([1,2],'A')); echo "\n"; $a->append(new Log([],'B')); echo "\n"; $a->append(new Log([3],'C')); echo "\n"; foreach($a as $k=>$v) { echo " $k=>$v ",$a->getIteratorIndex(),"\n"; } var_dump($a->current(),$a->key(),$a->getIteratorIndex(),$a->getInnerIterator(),count($a->getArrayIterator())); $a->append(new Log([9],'D')); echo "\n"; var_dump($a->current()); });
t('append2',function(){ $a=new AppendIterator; var_dump($a->valid(),$a->current(),$a->key(),$a->getInnerIterator(),$a->getIteratorIndex()); $a->next(); $a->rewind(); });
t('append foo',function(){ $a=new AppendIterator; $a->foo(); });
t('append ai',function(){ $a=new AppendIterator; $a->append(new ArrayIterator([1])); $a->getArrayIterator()->append(new ArrayIterator([2])); foreach ($a as $v) var_dump($v); $a->append(new stdClass); });
t('multi',function(){ $m=new MultipleIterator(MultipleIterator::MIT_KEYS_ASSOC); $m->attachIterator($i=new ArrayIterator([1,2]),'x'); try{ $m->attachIterator(new ArrayIterator([1]),'x'); }catch(Throwable $e){ echo get_class($e),$e->getMessage(),"\n"; } $m->attachIterator(new ArrayIterator([3]),4); foreach($m as $k=>$v) var_dump($k,$v); var_dump($m->countIterators(),$m->containsIterator($i),count($m),$m); $m->detachIterator($i); var_dump(count($m)); try { $m->current(); } catch (Throwable $e) { echo get_class($e),$e->getMessage(),"\n"; } $m->attachIterator($i,1.5); });
t('multi2',function(){ $m=new MultipleIterator(MultipleIterator::MIT_KEYS_ASSOC); $m->attachIterator(new ArrayIterator([1])); $m->rewind(); $m->current(); });
t('multi3',function(){ $m=new MultipleIterator(MultipleIterator::MIT_KEYS_ASSOC); $m->attachIterator(new ArrayIterator([1]),null); $m->attachIterator(new ArrayIterator([1]),[]); });
t('multi4',function(){ $m=new MultipleIterator(MultipleIterator::MIT_NEED_ANY); $m->attachIterator(new Log([1,2],'A')); $m->attachIterator(new Log([1],'B')); foreach($m as $k=>$v) { echo json_encode([$k,$v]),"\n"; } $m->setFlags(1); $m->rewind(); $m->next(); $m->next(); try{$m->key();}catch(Throwable $e){ echo get_class($e),$e->getMessage(),"\n"; } $m->current(); });
t('limit',function(){ $l=new LimitIterator(new Log([1,2,3,4]),1,2); foreach($l as $k=>$v) echo "$k=>$v ",$l->getPosition(),"\n"; $l->seek(1); echo "\n"; var_dump($l->current()); $l->seek(3); });
t('limit2',function(){ $l=new LimitIterator(new ArrayIterator([1,2,3,4]),1); $l->seek(3); var_dump($l->current()); try{$l->seek(0);}catch(Throwable $e){echo $e->getMessage(),"\n";} $l->seek(9); });
t('limit3',function(){ new LimitIterator(new ArrayIterator([]),-1); });
t('norewind',function(){ $l=new NoRewindIterator(new Log([1,2])); foreach($l as $k=>$v) { echo "$k=>$v\n"; $l->current(); } });
t('infinite',function(){ $l=new InfiniteIterator(new Log([1,2])); $n=0; foreach($l as $k=>$v) { echo "$k=>$v\n"; if(++$n>3) break; } });
t('regex',function(){ $r=new RegexIterator(new ArrayIterator(['a1','b','c22']),'/(\d)+/',RegexIterator::GET_MATCH); foreach($r as $k=>$v) echo json_encode([$k,$v]),"\n"; $r->setMode(4); $r->replacement='#'; foreach($r as $k=>$v) echo json_encode([$k,$v]),"\n"; var_dump($r->getPregFlags(),$r->getFlags(),$r->getMode(),$r->getRegex()); $r->setMode(9); });
t('regex2',function(){ new RegexIterator(new ArrayIterator([]),'foo'); });
t('regex3',function(){ new RegexIterator(new ArrayIterator([]),'/a/',7); });
t('regex4',function(){ $r=new RecursiveRegexIterator(new RecursiveArrayIterator(['a',['b','xa'],[]]),'/a/'); foreach(new RecursiveIteratorIterator($r) as $v) var_dump($v); });
class LR extends RecursiveIteratorIterator { function __construct(...$a){ parent::__construct(...$a);} function beginIteration():void{echo "<BI>";} function endIteration():void{echo "<EI>";} function beginChildren():void{echo "<BC>";} function endChildren():void{echo "<EC>";} function nextElement():void{echo "<NE>";} function callHasChildren():bool{ echo "<HC>"; return parent::callHasChildren(); } function callGetChildren():RecursiveIterator{ echo "<GC>"; return parent::callGetChildren(); } }
foreach([0,1,2] as $m) t("rii hooks $m",function() use($m){ $l=new LR(new RecursiveArrayIterator([1,[2,[],[3]],4]),$m); foreach($l as $k=>$v) echo is_array($v)?'A':$v,'@',$l->getDepth(),"\n"; echo "\n"; $l->setMaxDepth(0); foreach($l as $k=>$v) echo is_array($v)?'A':$v,"\n"; });
class BadCh extends RecursiveArrayIterator { function getChildren():?RecursiveArrayIterator { throw new Exception('gc'); } }
t('catch',function(){ $r=new RecursiveIteratorIterator(new BadCh([1,[2],3]),0,16); foreach($r as $v) var_dump($v); $r=new RecursiveIteratorIterator(new BadCh([1,[2],3])); foreach($r as $v) var_dump($v); });
t('tree',function(){ $t=new RecursiveTreeIterator(new RecursiveArrayIterator(['a'=>1,'b'=>['c'=>2,'d'=>['e'=>null]],'f'=>true]),0); $t->setPostfix('$'); foreach($t as $k=>$v) echo "[$k] $v\n"; $t->setPrefixPart(9,'x'); });
t('tree2',function(){ $t=new RecursiveTreeIterator(new RecursiveArrayIterator(['a'=>1,'b'=>['c'=>2]]),RecursiveTreeIterator::BYPASS_CURRENT); foreach($t as $k=>$v) echo "[$k] ",json_encode($v),' ',$t->getEntry(),' ',$t->getPrefix(),"\n"; });
