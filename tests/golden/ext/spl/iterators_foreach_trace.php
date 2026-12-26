<?php
// Traces of foreach over a RecursiveIteratorIterator and a heap, whose
// iterator funcs php runs without a frame.
class I extends RecursiveIteratorIterator {
    function endChildren(): void { throw new Exception('end'); }
}
class N extends RecursiveIteratorIterator {
    function endChildren(): void { throw new Exception('end'); }
    function next(): void { parent::next(); }
}
class H extends SplMinHeap {
    public $bad = false;
    function compare($a, $b): int { if ($this->bad) { throw new Exception('cmp'); } return parent::compare($a, $b); }
}
class A extends RecursiveArrayIterator { function valid(): bool { if (parent::valid() && parent::current() === 'x') { throw new Exception('valid'); } return parent::valid(); } }
function show(callable $f): void {
    try { $f(); } catch (Exception $e) { echo preg_replace('~/[^(]*/~', '', $e->getTraceAsString()), "\n\n"; }
}
$data = [1, [2, 3], 4];
show(function () use ($data) { foreach (new I(new RecursiveArrayIterator($data)) as $v); });
show(function () use ($data) { foreach (new N(new RecursiveArrayIterator($data)) as $v); });
show(function () use ($data) { $i = new I(new RecursiveArrayIterator($data)); foreach ($i as $k => $v) { if ($v === 3) { $i->next(); } } });
show(function () use ($data) { iterator_to_array(new I(new RecursiveArrayIterator($data)), false); });
show(function () { foreach (new RecursiveIteratorIterator(new A(['x'])) as $v); });
show(function () { foreach (new RecursiveTreeIterator(new A(['x'])) as $v); });
show(function () { foreach (new IteratorIterator(new RecursiveIteratorIterator(new A(['x']))) as $v); });
show(function () { $h = new H; foreach ([3, 1, 2, 5] as $x) { $h->insert($x); } $h->bad = true; foreach ($h as $v); });
