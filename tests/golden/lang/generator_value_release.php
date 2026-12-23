<?php
// The values a generator yielded, was sent or returned are released when it
// goes on, not at some later instruction.
class D
{
    public function __construct(public $n, public bool $throw = false) {}
    public function __destruct()
    {
        echo "~$this->n ";
        if ($this->throw) { throw new Exception("from $this->n"); }
    }
}
function id($x) { return $x; }
function rows(string $p, int $n) { for ($i = 0; $i < $n; $i++) { yield new D("$p$i"); } }
function keys() { for ($i = 0; $i < 3; $i++) { yield new D("k$i") => $i; } }
function chain($a) { $r = yield from rows('in', 2); try { yield $a; } catch (Exception $e) { echo 'in '; $a = null; } return $a; }
function sent() { $x = yield; echo 'got '; $x = null; echo 'gone '; $x = yield 1; $x = null; echo 'gone '; yield 2; }

foreach (rows('a', 3) as $k => $r) { $r = null; echo "row $k "; id($k); id($k); echo "| "; }
echo "\n";
foreach (rows('b', 3) as $k => $r) { echo "row $k "; }
$r = null; echo "\n";
foreach (keys() as $k => $v) { $k = null; echo "row $v "; id(1); echo "| "; }
echo "\n";
$g = rows('m', 3);
for ($i = 0; $i < 2; $i++) { $x = $g->current(); $x = null; echo 'next '; $g->next(); echo '| '; }
$g = null; echo "\n";
foreach (chain(new D('own')) as $r) { $r = null; echo 'body '; }
echo "end\n";
$g = sent(); $g->current(); $g->send(new D('s1')); echo '| '; $g->send(new D('s2')); echo "|\n";
// A generator that yields from another, let go while suspended.
$g = chain(1); $x = $g->current(); $x = null; echo 'drop ';
$g = sent(); $i = 0; while ($i < 3) { $i++; } echo "dropped\n"; $g = null;
$g = chain(1); $g->next(); $g = null; echo "null\n";
// What the destructor of the previous value throws: the loop is left before
// it takes the new one.
function throwing() { yield new D('t0', true); yield new D('t1'); }
$r = null;
try { foreach (throwing() as $r) { $r = 'body'; echo 'body '; } } catch (Exception $e) { echo $e->getMessage(), ' ', is_string($r) ? $r : 'taken', ' '; }
echo "\n";
// Results of builtins over generators.
echo count(iterator_to_array(rows('i', 2), false)), " counted\n";
array_map(function ($p) { $p = null; id(1); echo 'cb '; }, [new D('m1'), new D('m2')]); echo "mapped\n";
// A fiber: its argument, and a value it was resumed with.
$o = new D('arg');
$f = new Fiber(function ($x) { $GLOBALS['o'] = null; $x = null; $l = new D('local'); Fiber::suspend(1); });
$f->start($o); $f->resume(); echo "fiber\n";
$f = new Fiber(function () { $x = Fiber::suspend(1); $x = null; echo 'in '; Fiber::suspend(2); echo 'out '; });
$f->start(); $f->resume(new D('resumed')); echo 'suspended '; $f->resume(); echo "done\n";
