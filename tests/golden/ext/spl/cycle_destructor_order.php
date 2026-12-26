<?php
// Destructors of containers and elements collected together.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{public $l; public $m; function __construct(public $n){} function __destruct(){echo "d{$this->n}\n";}}
class L extends SplDoublyLinkedList{public $x; function __construct(public $n=0){} function __destruct(){echo "L{$this->n}\n";}} class Q extends SplObjectStorage{public $x; function __construct(public $n=0){} function __destruct(){echo "Q{$this->n}\n";}} class A extends ArrayObject{public $x; public $n; function __destruct(){echo "A{$this->n}\n";}}
class F extends SplFixedArray{public $x; public $n; function __destruct(){echo "F{$this->n}\n";}} class H extends SplPriorityQueue{public $x; function __construct(public $n=0){} function __destruct(){echo "H{$this->n}\n";}}
function t($name,$f){ echo "== $name\n"; $f(); gc_collect_cycles(); echo "collected\n"; }
t('self',function(){ $l=new L(1); $l[]=new D(1); $l[]=$l; $l[]=new D(2); });
t('two',function(){ $l=new L(1); $k=new L(2); $l[]=new D(1); $l[]=$k; $l[]=new D(2); $k[]=new D(3); $k[]=$l; $k[]=new D(4); });
t('prop',function(){ $l=new L(1); $l->x=new D(0); $l[]=$a=new D(1); $l[]=$b=new D(2); $a->l=$l; $b->l=$l; $b->m=$a;});
t('plain',function(){ $l=new SplDoublyLinkedList; $l[]=$a=new D(1); $l[]=$b=new D(2); $l[]=$c=new D(3); $c->l=$l; });
t('plain2',function(){ $a=new D(0); $a->l=$l=new SplQueue; $l[]=$b=new D(1); $l[]=$c=new D(2); $c->l=$a; $b->l=$c; });
t('array',function(){ $a=new D(0); $a->l=[$l=new SplStack,new D(9)]; $l[]=$b=new D(1); $l[]=[$c=new D(2),new D(3)]; $c->l=$a; });
t('iter',function(){ $l=new L(1); $l[]=$a=new D(1); $l[]=$b=new D(2); $l->rewind(); $l->next(); $a->l=$l; });
t('iter2',function(){ $l=new L(1); $l[]=$a=new D(1); $l[]=$b=new D(2); $l->rewind(); $l->offsetUnset(0); $a->l=$l; });
t('storage',function(){ $l=new Q(1); $l[$a=new D(1)]=new D(2); $l[$b=new D(3)]=$l; $a->l=$b; });
t('ao',function(){ $l=new A; $l->n=1; $l[]=$a=new D(1); $l[]=$b=new D(2); $b->l=$l; $l->x=new D(3); });
t('ao2',function(){ $o=new D(5); $l=new A($o); $l->n=1; $o->l=$l; $l->x=new D(3); });
t('fixed',function(){ $l=new F(3); $l->n=1; $l[0]=$a=new D(1); $l[1]=$b=new D(2); $l[2]=$l; $l->x=new D(3); });
t('heap',function(){ $l=new H(1); $l->insert($a=new D(1),1); $l->insert($b=new D(2),new D(7)); $a->l=$l; $l->x=new D(3); });
t('mixed',function(){ $l=new L(1); $q=new Q(1); $f=new F(2); $f->n=1; $l[]=$q; $q[$f]=$d=new D(1); $f[0]=$l; $f[1]=new D(2); $d->l=$l; });
t('nodtorlist',function(){ $l=new SplDoublyLinkedList; $k=new SplDoublyLinkedList; $l[]=$k; $k[]=$l; $l[]=new D(1); $k[]=new D(2); $l[]=new D(3); });
