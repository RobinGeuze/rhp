<?php
// What foreach over the other iterators holds.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{function __construct(public $n){} function __destruct(){echo "d{$this->n}\n";}}
$m=function($i){return new D($i);};
foreach(new CallbackFilterIterator(new ArrayIterator([1,2]),fn()=>true) as $k=>$o){ echo "$o\n"; }
$q=new SplQueue; $q[]=new D('q1'); $q[]=new D('q2'); $q->setIteratorMode(SplQueue::IT_MODE_DELETE); foreach($q as $o){ $o=null; echo "body\n"; } echo "end\n";
$h=new SplPriorityQueue; $h->insert(new D('p1'),1); $h->insert(new D('p2'),2); foreach($h as $o){ $o=null; echo "body\n"; } echo "end\n";
$a=new ArrayObject([new D('a1'),new D('a2')]); foreach($a as $k=>$o){ unset($a[$k]); $o=null; echo "body\n"; } echo "end\n";
$a=new SplFixedArray(2); $a[0]=new D('f0'); $a[1]=new D('f1'); foreach($a as $k=>$o){ $a[$k]=null; $o=null; echo "body\n"; } echo "end\n";
$l=[new D('l1'),new D('l2')]; foreach($l as $k=>$o){ unset($l[$k]); $o=null; echo "body\n"; } echo "end\n"; $l=null; echo "z\n";
$m=new MultipleIterator; $m->attachIterator(new ArrayIterator([new D('m1')])); foreach($m as $o){ $o=null; echo "body\n"; } $m=null; echo "end\n";
$g=new LimitIterator(new IteratorIterator(new ArrayIterator([new D('i1'),new D('i2')])),1); foreach($g as $o){ $o=null; echo "body\n"; } $g=null; echo "end\n";
$c=new CachingIterator(new ArrayIterator([new D('c1'),new D('c2')]),CachingIterator::FULL_CACHE); foreach($c as $o){ $o=null; echo "body\n"; } $c=null; echo "end\n";
