<?php
class D { function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; } }
$l = new SplDoublyLinkedList; $l->setIteratorMode(1);
$l->push(new D(1)); $l->push(new D(2)); $l->push(3);
foreach ($l as $i) { echo "in\n"; unset($i); echo "after\n"; }
echo "end\n";
$l->push(new D(4)); $l->push(new D(5));
$l->rewind(); echo "r\n"; $l->next(); echo "n\n"; $l->next(); echo "n\n";
$h = new SplMinHeap; $h->insert([1, new D(6)]); $h->insert([2, new D(7)]);
foreach ($h as $x) { unset($x); echo "h\n"; }
$q = new SplPriorityQueue; $q->insert(new D(8), 1); $q->insert(new D(9), 2);
foreach ($q as $x) { unset($x); echo "h\n"; }
$l = new SplDoublyLinkedList; $l->setIteratorMode(1);
$l->push(new D(1)); $l->push(3);
$l->rewind(); echo "r\n"; $l->next(); echo "n\n"; 
foreach ($l as $i) {}
echo "--\n";
$l->push(new D(1)); $l->push(3);
foreach ($l as $i) { echo "in\n"; $i = null; echo "after\n"; }
$l->push(new D(1)); $l->push(3);
$l->shift(); echo "s\n";
