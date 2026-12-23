<?php
// SPL structures as libraries use them: a work queue, a priority queue, a
// heap, an object set and an ArrayIterator.
final class Job { public function __construct(public int $n) {} }
$t = 0;
for ($pass = 0; $pass < 35; $pass++) {
    $q = new SplQueue();
    $set = new SplObjectStorage();
    for ($i = 0; $i < 1000; $i++) { $q->enqueue(new Job($i)); }
    while (!$q->isEmpty()) {
        $j = $q->dequeue();
        if (!isset($set[$j])) { $set[$j] = $j->n; }
        $t += $set[$j];
    }
    $p = new SplPriorityQueue();
    $h = new SplMinHeap();
    foreach ($set as $j) {
        $p->insert($j, $j->n * 7919 % 1009);
        $h->insert($j->n * 7919 % 1013);
    }
    for ($i = 1; $i <= 300; $i++) { $t += $p->extract()->n * $i + $h->extract(); }
    $a = new ArrayObject(range(1, 500));
    foreach ($a as $k => $v) { $t += $k * $v + $a[$k]; }
}
echo $t, "\n";
