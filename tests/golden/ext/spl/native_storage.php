<?php
// SplObjectStorage, the lists and the heaps, whose elements are native:
// order of releases, positions, traces, and a subclass's methods.
class D { public function __construct(public $n) {} public function __destruct() { echo "~{$this->n} "; } }
class S2 extends SplObjectStorage {}
class S3 extends SplObjectStorage { public function getHash($o): string { return $o->n; } }
class S4 extends SplObjectStorage { public function offsetGet($o): mixed { return 'own'; } public function offsetExists($o): bool { return true; } }
function t($f) { try { echo json_encode($f()), "\n"; } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }

foreach (['SplObjectStorage', 'S2', 'S3', 'S4'] as $c) {
    echo "-- $c\n";
    $s = new $c;
    $a = new D('a'); $b = new D('b'); $x = new D('c');
    $s[$a] = new D('info a'); $s[$b] = null; $s->offsetSet($x, 3);
    $s[$a] = new D('second'); echo "replaced\n";
    var_dump(isset($s[$b]), empty($s[$b]), isset($s[new D('z')]), count($s));
    t(fn() => $s[$b]);
    t(fn() => $s[new D('z')]);
    t(fn() => $s[1]);
    t(fn() => $s->offsetExists('x'));
    foreach ($s as $i => $o) { echo $i, $o->n, json_encode($s->getInfo()), ' '; $s->setInfo("i$i"); }
    echo $s->key(), json_encode($s->valid()), "\n";
    $s->rewind(); $s->next(); echo $s->key(), $s->current()->n, "\n";
    unset($s[$a]); echo $s->key(), $s->current()->n, "\n";
    $s->offsetUnset($b); echo $s->key(), $s->current()->n, "\n";
    $s[$a] = 1; $s[$b] = 2; $s->rewind(); $s->seek(2); echo $s->current()->n; $s->seek(1); echo $s->current()->n, "\n";
    $k = clone $s; $k->removeAllExcept($s); echo count($k), $k->removeAll($s), count($s), json_encode($k == $s), "\n";
    unset($k); $o = new D('kept'); $s[$o] = [new D('in')]; unset($o); echo "gone\n"; $s = null; echo "\n";
    unset($a, $b, $x); echo "\n";
}

echo "-- same hash\n";
$s = new S3; $s[new D('k')] = 1; $s[$l = new D('k')] = 2; var_dump(count($s)); foreach ($s as $o) var_dump($o === $l);
$s = $l = $o = null; echo "\n";

foreach (['SplDoublyLinkedList', 'SplQueue', 'SplStack'] as $c) {
    echo "-- $c\n";
    $l = new $c;
    foreach (['a', 'b', 'c', 'd'] as $n) $l->push(new D($n));
    $l->unshift(new D('u')); $l->add(2, new D('m')); $l->add(6, new D('e'));
    foreach ($l as $i => $v) { echo $i, $v->n, ' '; foreach ($l as $w) { echo $w->n; break; } }
    unset($v, $w); echo "\n";
    $l[1] = new D('new'); echo "\n"; unset($l[3]); echo count($l), $l->top()->n, $l->bottom()->n, "\n";
    $l->rewind(); $l->next(); $l->next(); echo $l->key(), $l->current()->n; $l->prev(); echo $l->key(), $l->current()->n;
    unset($l[1]); echo json_encode([$l->valid(), $l->current(), $l->key()]), "\n";
    $l->pop(); $l->shift(); $l->push(new D('p')); $l->unshift(new D('q')); foreach ($l as $i => $v) echo $i, $v->n, ' '; unset($v); echo "\n";
    $copy = clone $l; $copy->pop(); echo count($copy), count($l), "\n"; unset($copy); echo "\n";
    $u = unserialize(serialize($l)); foreach ($u as $v) echo $v->n; unset($u, $v); echo "\n";
    t(fn() => $l['x']); t(fn() => $l[99]); t(fn() => $l->add(-1, 1));
    $l->setIteratorMode($l->getIteratorMode() & 2 | SplDoublyLinkedList::IT_MODE_DELETE);
    foreach ($l as $i => $v) { echo "[$i{$v->n}] "; } unset($v); echo count($l), "\n";
    $l = null; echo "\n";
    t(fn() => (new $c)->pop()); t(fn() => (new $c)->shift()); t(fn() => (new $c)->top());
}
$q = new SplQueue; $sum = 0;
for ($i = 0; $i < 1000; $i++) { $q[] = $i; $q->enqueue(-$i); $sum += $q->dequeue(); } echo $sum, ' ', count($q), ' ', $q[500], "\n";

class Own extends SplHeap { protected function compare($a, $b): int { return strlen($a) <=> strlen($b); } }
class Rev extends SplMinHeap { public $n = 0; protected function compare($a, $b): int { $this->n++; return parent::compare($b, $a); } }
class Bad extends SplMaxHeap { protected function compare($a, $b): int { if ($a === 3 || $b === 3) throw new Exception('three'); return $a <=> $b; } }
class Busy extends SplMinHeap { protected function compare($a, $b): int { try { $this->insert(1); } catch (Exception $e) { echo $e->getMessage(), ' '; } echo $this->count(), ' '; return $b <=> $a; } }
echo "-- heaps\n";
foreach (['SplMinHeap', 'SplMaxHeap', 'Own', 'Rev'] as $c) {
    $h = new $c;
    foreach (['pear', 'fig', '10', '9', 'banana', 'kiwi'] as $v) $h->insert($v);
    echo $h->top(), count($h), ' '; $h->next(); echo $h->extract(), ' ';
    foreach (clone $h as $k => $v) echo $k, $v, ' '; echo count($h), "\n";
}
$h = new Bad; $h->insert(1); $h->insert(2);
t(fn() => $h->insert(3)); t(fn() => $h->isCorrupted()); t(fn() => $h->extract()); t(fn() => count($h)); t(fn() => $h->top());
t(function () use ($h) { foreach ($h as $v) return $v; });
$h->recoverFromCorruption(); t(fn() => $h->top()); t(fn() => $h->extract());
$h = new Busy; $h->insert(5); $h->insert(4); $h->insert(3); echo $h->extract(), "\n";
$h = new SplMaxHeap; foreach ([1.5, 2, '3', null, [1], true] as $v) $h->insert($v); while (!$h->isEmpty()) echo json_encode($h->extract()), ' '; echo "\n";
t(fn() => $h->extract()); t(fn() => $h->top()); t(fn() => [$h->current(), $h->key(), $h->valid()]);
$h = new SplMinHeap; $h->insert([2, $a = new D('two')]); $h->insert([1, $b = new D('one')]); unset($a, $b); $h->next(); echo "next\n"; $h = null; echo "\n";

echo "-- queue\n";
$p = new SplPriorityQueue;
foreach ([[1, 'low'], [10, 'high'], [5, 'mid'], [10, 'high2'], [2.5, 'half']] as [$n, $v]) $p->insert($v, $n);
echo $p->top(), ' '; $p->setExtractFlags(SplPriorityQueue::EXTR_BOTH); echo json_encode($p->extract()), ' ';
$p->setExtractFlags(SplPriorityQueue::EXTR_PRIORITY); echo $p->extract(), "\n";
print_r($p); echo str_replace("\0", '?', serialize($p)), "\n";
foreach ($p as $k => $v) echo $k, '=>', $v, ' '; echo count($p), "\n";
$p = new class extends SplPriorityQueue { public function compare($a, $b): int { return $b <=> $a; } };
foreach ([3, 1, 2] as $i) $p->insert(new D("p$i"), $i); echo $p->extract()->n, ' '; $p->next(); echo count($p), ' '; $p = null; echo "\n";

// foreach over a SplFixedArray: a position in the live array.
$fa = SplFixedArray::fromArray([1, null, 'c', 4, 5]);
foreach ($fa as $k => $v) {
    echo $k, '=', json_encode($v), ' ';
    if ($k === 0) { $fa[1] = 'written'; }
    if ($k === 2) { $fa->setSize(4); }
    if ($k === 3) { $fa->setSize(6); $fa[4] = new ArrayObject([$k]); }
    foreach ($fa as $in) { if ($in === 'c') { break; } echo '.'; }
}
echo "\n";
foreach (new SplFixedArray(0) as $v) { echo 'never'; }
class Doubled extends SplFixedArray { function offsetGet($i): mixed { return 'got'; } }
$d = new Doubled(2); $d[0] = 7;
foreach ($d as $k => $v) { var_dump($k, $v, $d[$k]); }
