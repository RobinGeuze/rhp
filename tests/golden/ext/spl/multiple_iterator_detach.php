<?php
// Iterators detached while a MultipleIterator goes over them.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class DI extends ArrayIterator {
    public $in, $what, $m, $name;
    function act($in) {
        echo "$this->name.$in ";
        if ($in !== $this->in) { return; }
        $this->in = null;
        if ($this->what === 'unset') { unset($this->m[$this]); } else { $this->m->detachIterator($this->what ?? $this); }
    }
    function current(): mixed { $this->act('current'); return parent::current(); }
    function key(): string|int|null { $this->act('key'); return parent::key(); }
    function valid(): bool { $this->act('valid'); return parent::valid(); }
    function next(): void { $this->act('next'); parent::next(); }
    function rewind(): void { $this->act('rewind'); parent::rewind(); }
}
foreach (['current', 'key', 'valid', 'next', 'rewind'] as $in) {
    foreach ([0, 1, 2] as $who) {
        foreach (['self', 'first', 'unset'] as $what) {
            $m = new MultipleIterator(MultipleIterator::MIT_KEYS_ASSOC);
            $its = [];
            foreach (['a', 'b', 'c'] as $i => $n) {
                $its[$i] = $d = new DI([$n . 1, $n . 2]);
                $d->name = $n; $d->m = $m;
                $m->attachIterator($d, $n);
            }
            $its[$who]->in = $in;
            $its[$who]->what = match ($what) { 'self' => null, 'first' => $its[0], 'unset' => 'unset' };
            echo "$in $who $what: ";
            if ($in === 'rewind') { $m->rewind(); }
            elseif ($in === 'next') { $m->next(); }
            else { echo json_encode($m->$in()), ' '; }
            echo $m->countIterators(), "\n";
        }
    }
}
