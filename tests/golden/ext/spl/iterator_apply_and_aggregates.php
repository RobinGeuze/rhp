<?php
function t($n,$f){ echo "-- $n\n"; try { $r=$f(); if ($r!==null) var_dump($r); } catch (Throwable $e) { echo get_class($e),': ',$e->getMessage(),"\n"; } }
class Log implements Iterator { function __construct(public $a,public $n='L'){} private $i=0;
 function current():mixed{ echo "[$this->n c]"; return $this->a[$this->i]; } function key():mixed{ echo "[$this->n k]"; return $this->i; }
 function next():void{ echo "[$this->n n]"; $this->i++; } function valid():bool{ echo "[$this->n v]"; return $this->i<count($this->a); } function rewind():void{ echo "[$this->n r]"; $this->i=0; } }
class Agg implements IteratorAggregate { function __construct(public $i){} function getIterator():Traversable{ return $this->i; } }
t('it_apply',function(){ $l=new Log([1,2,3]); foreach ([true,false,null,0,1,'0'] as $v) { var_dump(iterator_apply($l,function() use($v){ return $v; })); } });
t('it_apply2',function(){ $l=new Log([1,2,3]); $n=0; var_dump(iterator_apply($l,function($l) use(&$n){ return ++$n<2; },[$l])); });
t('it_count',function(){ var_dump(iterator_count(new Log([1,2,3])), iterator_count(new Agg(new Agg(new Log([1])))), iterator_count([1,2])); });
t('count dll',function(){ $q=new SplQueue; $q[]=1; $q[]=2; $s=new SplStack; $s[]=1; $s[]=2; $s[]=3; var_dump(iterator_count($q),iterator_count($s), iterator_apply($q,fn()=>true)); });
t('count gen',function(){ $g=(function(){ yield 1; yield 2; })(); var_dump(iterator_count($g)); });
t('count others',function(){ $h=new SplMinHeap; $h->insert(1); $h->insert(2); $s=new SplObjectStorage; $s[new stdClass]=1; var_dump(iterator_count($h),count($h),iterator_count($s),iterator_count(new SplFixedArray(3)),iterator_count(new ArrayObject([1,2]))); });
t('ii agg',function(){ $a=new Agg($b=new Agg(new Log([1,2]))); $i=new IteratorIterator($a); var_dump($i->getInnerIterator()===$b); foreach($i as $k=>$v) echo "$k=>$v\n"; });
t('ii same',function(){ $a=new Agg(null); $a->i=$a; new IteratorIterator($a); });
t('ii bad',function(){ $a=new Agg(new Agg(null)); $a->i->i=$a->i; new IteratorIterator($a); });
