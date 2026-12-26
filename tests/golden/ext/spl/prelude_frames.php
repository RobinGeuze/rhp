<?php
// Methods of built-in classes: exceptions thrown inside them and inside what
// they call show the user's file and line, no frames of the engine's own,
// and the errors an internal function gives for its arguments.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
function show(Throwable $e) {
    do {
        echo get_class($e), ': ', $e->getMessage(), ' @', $e->getLine(), "\n";
        foreach ($e->getTrace() as $f) {
            echo '   ', $f['class'] ?? '', $f['type'] ?? '', $f['function'], '(', implode(', ', array_map(fn($a) => is_object($a) ? get_class($a) : json_encode($a), $f['args'] ?? [])), ')', isset($f['line']) ? ' @' . $f['line'] : ' internal', "\n";
        }
    } while ($e = $e->getPrevious());
}
function run(callable $f) { for ($i = 0; $i < 2; $i++) try { var_dump($f()); } catch (Throwable $e) { show($e); } }
class Odd extends FilterIterator {
    function accept(): bool { $v = $this->current(); if ($v === 'bad') throw new LogicException("item $v"); return $v % 2 == 1; }
}
class Thrower extends ArrayIterator {
    function current(): mixed { $v = parent::current(); if ($v === 9) throw new DomainException('nine'); return $v; }
    function offsetGet($k): mixed { return 'got ' . parent::offsetGet($k); }
}
class Counted extends ArrayObject { function count(): int { return parent::count() + 100; } }
class Str { function __toString(): string { return 'k'; } }
class BadStr { function __toString(): string { throw new Exception('no string'); } }

run(fn() => iterator_to_array(new Odd(new ArrayIterator([1, 2, 3])), false));
run(fn() => iterator_to_array(new Odd(new ArrayIterator([1, 'bad', 3])), false));
run(function () { foreach (new Odd(new Thrower([1, 3, 9])) as $k => $v) echo "$k=>$v\n"; });
run(function () { $it = new ArrayIterator([1, 2]); $it->seek(5); });
run(function () { $it = new ArrayIterator([1, 2]); $it->seek('x'); });
run(function () { $it = new ArrayIterator([1, 2]); return $it->count(1); });
run(function () { $o = new Counted([1, 2]); return [count($o), $o->count(), $o->getIterator()->count()]; });
run(function () { $o = new Thrower(['k' => 1]); return [$o['k'], $o->offsetExists('k'), isset($o['z']), $o->offsetGet('k')]; });
run(function () { $l = new SplDoublyLinkedList; $l->push(1); $l->push(2); $l->offsetGet(7); });
run(function () { $l = new SplFixedArray(2); $l[0] = 1; $l[5] = 1; });
run(function () { $s = new SplObjectStorage; $o = new Str; $s[$o] = 5; return [$s[$o], count($s), $s->contains($o)]; });
run(function () { $q = new SplPriorityQueue; $q->insert('a', 1); $q->insert('b', 5); return [$q->extract(), $q->count(), $q->extract(), $q->extract()]; });
run(function () { $i = new LimitIterator(new ArrayIterator(range(1, 9)), 2, 3); return implode(',', iterator_to_array($i, false)); });
run(fn() => new LimitIterator(new ArrayIterator([]), -1));
run(function () { $c = new CachingIterator(new ArrayIterator([new BadStr])); foreach ($c as $x) echo (string) $c; });
run(function () { $a = new AppendIterator; $a->append(new ArrayIterator([1])); $a->append(new ArrayIterator([2])); return implode(',', iterator_to_array($a, false)); });
run(function () { $r = new RecursiveIteratorIterator(new RecursiveArrayIterator([1, [2, [3]], 4])); $s = ''; foreach ($r as $v) $s .= $r->getDepth() . ':' . $v . ' '; return $s; });
run(function () { $c = new CallbackFilterIterator(new ArrayIterator([1, 2, 3]), function ($v, $k, $it) { if ($v == 3) throw new Exception(get_class($it)); return $v > 1; }); foreach ($c as $v) echo $v, "\n"; });
run(fn() => (new ArrayObject([1]))->offsetGet());
run(fn() => (new ArrayObject([1, 2]))->setFlags(null));
