<?php
// Methods that mostly run without a frame: whatever has something to say, to
// call or to release takes the ordinary way, at the same call sites.
class D { function __construct(public $n) {} function __destruct() { echo "~{$this->n} "; } }
function trace(Throwable $e) {
    echo get_class($e), ': ', $e->getMessage(), ' at ', $e->getLine();
    foreach ($e->getTrace() as $f) { echo ' < ', $f['class'] ?? '', $f['type'] ?? '', $f['function'], '(', count($f['args'] ?? []), ')'; }
    echo "\n";
}
set_error_handler(function ($no, $msg, $file, $line) {
    echo "[$msg at $line";
    foreach (array_slice(debug_backtrace(), 1) as $f) { echo ' < ', $f['class'] ?? '', $f['type'] ?? '', $f['function']; }
    echo "]\n";
    return true;
});

echo "-- ArrayObject and ArrayIterator\n";
class Loud extends ArrayObject {
    function offsetSet($k, $v): void { echo 'set(', json_encode($k), ') '; parent::offsetSet($k, $v); }
    function offsetGet($k): mixed { echo "get($k) "; return parent::offsetGet($k); }
}
foreach ([new ArrayObject([1, 'k' => 'v']), new ArrayIterator([1, 'k' => 'v']), new Loud([1, 'k' => 'v'])] as $o) {
    foreach ([0, 'k', '0', 'none', 1.5, true, null, [], 0] as $k) {
        try { echo json_encode($o->offsetExists($k)), ' ', json_encode($o->offsetGet($k)), "\n"; } catch (Throwable $e) { trace($e); }
    }
    foreach ([5, 'x', null, 1.5, [], 6] as $k) {
        try { $o->offsetSet($k, $k); echo count($o), ' ', $o->count(), "\n"; } catch (Throwable $e) { trace($e); }
    }
    $r = $o->append('last');
    var_dump($r);
    echo json_encode($o->getArrayCopy()), "\n";
}
$copy = $o->getArrayCopy();
$o->offsetSet('k', 'changed');
echo $copy['k'], ' ', $o->offsetGet('k'), "\n";

echo "-- backed by objects\n";
class P { public $a = 1; protected $b = 2; }
$o = @new ArrayObject(new P);
$o->offsetSet('c', 3);
echo $o->count(), ' ', $o->offsetGet('a'), ' ', json_encode($o->offsetExists('b')), "\n";
try { $o->append(1); } catch (Throwable $e) { trace($e); }
$in = new ArrayObject([1, 2, 3]);
$it = $in->getIterator();
for ($it->rewind(); $it->valid(); $it->next()) {
    echo $it->key(), '=>', $it->current(), ' ';
    if ($it->key() === 1) { $in->append(4); $it->offsetSet(9, 'nine'); }
}
echo $it->count(), json_encode([$it->current(), $it->key(), $it->valid()]), "\n";
$it->rewind();
$in->offsetUnset(0);
echo json_encode([$it->current(), $it->key()]), "\n";
$in->exchangeArray(['a', 'b']);
echo json_encode([$it->current(), $it->key(), $it->valid()]), "\n";
$o = new ArrayObject([3, 1, 2]);
$o->uasort(function ($a, $b) use ($o) {
    static $once;
    if (!$once) { $once = 1; try { $o->offsetSet(0, 1); } catch (Throwable $e) { echo $e->getMessage(), ' '; } echo $o->count(), "\n"; }
    return $a <=> $b;
});

echo "-- releases\n";
$o = new ArrayObject;
$o->append(new D(1));
$o->append(new D(2));
$o->offsetSet(0, new D(3));
echo "replaced\n";
$o->offsetSet(1, 'x');
echo "gone\n";
$o->offsetGet(0);
echo $o->offsetGet(0)->n, "\n";
$q = new SplQueue;
$q->enqueue(new D(4)); $q->enqueue(new D(5)); $q->push(new D(6));
$q->dequeue();
echo "unused\n";
$st = new SplStack; $st->push($q[0]); $st->push(new D(11));
$st->pop(); $st->pop();
echo "popped\n";
$d = $q->shift();
echo "used\n";
$d = null;
echo "null\n";
$q = null;
echo "queue\n";
echo (new ArrayObject([new D(7)]))->offsetGet(0)->n, "\n";
echo (new ArrayObject([new D(8), 1]))->count(), "\n";
$h = new SplPriorityQueue;
$h->insert(new D(9), 1); $h->insert(new D(10), 2);
$h->extract();
echo "extracted\n";
$h = null;
$o = null;
echo "\n";

echo "-- lists\n";
$l = new SplDoublyLinkedList;
foreach (['pop', 'shift', 'top', 'bottom'] as $m) { try { $l->$m(); } catch (Throwable $e) { trace($e); } }
try { $l->pop(); } catch (Throwable $e) { trace($e); }
for ($i = 0; $i < 12; $i++) { $l->push($i); }
$l->unshift('first');
$l->push('last');
unset($l[5]);
$l->pop(); $l->pop();
$l->push('again');
echo $l->count(), json_encode($l->isEmpty()), $l->top(), $l->bottom(), $l->shift(), "\n";
for ($l->rewind(); $l->valid(); $l->next()) { echo $l->key(), ':', $l->current(), ' '; }
echo json_encode($l->current()), "\n";
$l->setIteratorMode(SplDoublyLinkedList::IT_MODE_DELETE);
for ($l->rewind(); $l->valid(); $l->next()) { echo $l->key(), ':', $l->current(), '/', $l->count(), ' '; }
echo "\n";
$s = new SplStack;
$s->push(1); $s->push(2);
for ($s->rewind(); $s->valid(); $s->next()) { echo $s->key(), ':', $s->current(), ' '; }
echo "\n";

echo "-- storage\n";
class Same extends SplObjectStorage { function getHash($o): string { echo 'hash '; return get_class($o); } }
$a = new stdClass; $b = new stdClass; $c = fn() => 1;
foreach ([new SplObjectStorage, new Same] as $s) {
    foreach ([$a, $b, $c, $a] as $i => $x) { $s->offsetSet($x, $i); }
    $s->offsetSet($a, [1]); $s->offsetSet($a, 'info');
    echo $s->count(), ' ', $s->offsetGet($a), ' ', json_encode($s->offsetExists($b)), "\n";
    foreach ([1, new stdClass] as $x) {
        try { echo json_encode($s->offsetExists($x)); echo $s->offsetGet($x); } catch (Throwable $e) { trace($e); }
    }
    for ($s->rewind(); $s->valid(); $s->next()) { echo $s->key(), get_class($s->current()), ' '; }
    try { $s->current(); } catch (Throwable $e) { trace($e); }
}

echo "-- heaps\n";
class Len extends SplMaxHeap { protected function compare($a, $b): int { return strlen($a) <=> strlen($b); } }
$h = new Len;
foreach (['aaa', 'b', 'cc', 'dddd'] as $x) { $h->insert($x); }
while ($h->valid()) { echo $h->extract(), ' '; }
foreach ([new SplMinHeap, new SplMaxHeap] as $h) {
    foreach ([5, 3, 9, 3, 7.5, '8', 1, 6] as $x) { $h->insert($x); }
    echo $h->count(), json_encode($h->isEmpty()), ': ';
    while (!$h->isEmpty()) { echo json_encode($h->extract()), ' '; }
    try { $h->extract(); } catch (Throwable $e) { trace($e); }
}
$h = new SplPriorityQueue;
foreach ([2, 1, 2, 3, 2, 1] as $i => $p) { $h->insert("v$i", $p); }
$h->setExtractFlags(SplPriorityQueue::EXTR_BOTH);
echo json_encode($h->extract()), ' ';
$h->setExtractFlags(SplPriorityQueue::EXTR_DATA);
while ($h->count()) { echo $h->extract(), ' '; }
echo "\n";

echo "-- fixed arrays\n";
$f = new SplFixedArray(3);
foreach ([0, 2, '1', 3, -1, 'x', 0] as $i) {
    try { $f->offsetSet($i, $i); echo json_encode($f->offsetGet($i)), ' ', $f->getSize(), $f->count(), "\n"; } catch (Throwable $e) { trace($e); }
}
echo json_encode($f), "\n";
echo "end\n";
