<?php
// What the outer iterators hold after a method of the inner one threw, and
// the arguments in the trace.
class It implements Iterator {
    public $i = 0;
    public $t = '';
    function __construct(public $n = 3) {}
    function l($m) { if ($this->t === $m) { throw new RuntimeException($m); } }
    function rewind(): void { $this->i = 0; }
    function valid(): bool { $this->l('valid'); return $this->i < $this->n; }
    function current(): mixed { $this->l('current'); return "v$this->i"; }
    function key(): mixed { $this->l('key'); return $this->i; }
    function next(): void { $this->i++; $this->l('next'); }
}
class F extends FilterIterator {
    public $t = false;
    function accept(): bool { if ($this->t) { throw new RuntimeException('accept'); } return true; }
}
foreach (['next', 'valid', 'current', 'key'] as $t) {
    foreach (['CachingIterator', 'AppendIterator', 'NoRewindIterator', 'IteratorIterator', 'LimitIterator', 'F'] as $c) {
        $it = new It;
        if ($c === 'AppendIterator') {
            $o = new $c;
            $o->append($it);
        } else {
            $o = $c === 'CachingIterator' ? new $c($it, 0) : new $c($it);
        }
        $o->rewind();
        $it->t = $t;
        echo "$c $t: ";
        try { $o->next(); } catch (Exception $e) { echo $e->getMessage(); }
        $it->t = '';
        echo ' ', json_encode([$o->valid(), $o->current(), $o->key()]), "\n";
    }
}
$o = new F(new It);
$o->rewind();
$o->t = true;
try { $o->next(); } catch (Exception $e) { echo $e->getMessage(); }
echo ' ', json_encode([$o->valid(), $o->current(), $o->key()]), "\n";

function trace(Throwable $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
    foreach ($e->getTrace() as $f) {
        $a = array_map(fn($v) => is_object($v) ? get_class($v) : json_encode($v), $f['args'] ?? []);
        if (!str_contains($f['function'], '{closure')) { echo '  ', $f['class'] ?? '', ' ', $f['function'], '(', implode(', ', $a), ")\n"; }
    }
}
class Ag implements IteratorAggregate {
    function __construct(public $f) {}
    function getIterator(): Traversable { return ($this->f)(); }
}
$gen = function () { yield 1; throw new Exception('gen'); };
$closed = (function () { yield 1; })();
foreach ($closed as $_) {}
$thrower = new Ag(fn() => throw new DomainException('x'));
foreach ([
    fn() => new IteratorIterator($thrower),
    fn() => iterator_apply(new Ag(fn() => new ArrayIterator([1])), function () { throw new Exception('cb'); }),
    fn() => iterator_count(new Ag($gen)),
    fn() => iterator_count($closed),
    fn() => iterator_apply($closed, fn() => 1),
    fn() => iterator_to_array($closed),
] as $f) {
    try { $f(); } catch (Throwable $e) { trace($e); }
}
