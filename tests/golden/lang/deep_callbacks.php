<?php

// php nests callbacks, magic methods and iterators thousands of levels deep
// within its stack limit.

class N implements IteratorAggregate
{
    public function __construct(public $c = null) {}

    public function map() { return $this->c ? array_sum(array_map([$this->c, 'map'], [1])) + 1 : 0; }
    public function cuf() { return $this->c ? call_user_func([$this->c, 'cuf']) + 1 : 0; }
    public function cufa() { return $this->c ? call_user_func_array([$this->c, 'cufa'], []) + 1 : 0; }
    public function str() { return strlen((string) $this); }
    public function __toString() { return $this->c ? "x$this->c" : ''; }
    public function get() { return $this->zz; }
    public function __get($n) { return $this->c ? $this->c->zz + 1 : 0; }
    public function closure() { return $this->c ? (function () { return $this->c->closure(); })->call($this) + 1 : 0; }
    public function reflection() { return $this->c ? (new ReflectionMethod($this->c, 'reflection'))->invoke($this->c) + 1 : 0; }
    public function replace() { return $this->c ? preg_replace_callback('/$/', fn () => $this->c->replace() + 1, '') : 0; }
    public function sort()
    {
        if (!$this->c) return 0;
        $a = [2, 1];
        $n = 0;
        usort($a, function () use (&$n) { $n = $this->c->sort() + 1; return 0; });
        return $n;
    }
    public function getIterator(): Iterator { yield 1; if ($this->c) yield from $this->c; }
    public function iterate() { return iterator_count($this); }
}

foreach (['map', 'cuf', 'cufa', 'str', 'get', 'closure', 'reflection', 'replace', 'sort', 'iterate'] as $m) {
    $x = null;
    for ($i = 0; $i < 5000; $i++) {
        $x = new N($x);
    }
    echo $m, ' ', $x->$m(), "\n";
    while ($x) {
        $x = $x->c;
    }
}

// Without an end, the limit is reached all the same.
class Endless { public function __toString() { return "x$this"; } }
try {
    (string) new Endless;
} catch (Error $e) {
    echo get_class($e), ': ', preg_replace('/\d+/', 'N', $e->getMessage()), "\n";
}
