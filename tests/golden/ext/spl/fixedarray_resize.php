<?php
// Resizes during a foreach and from element destructors.
final class D { public function __construct(public string $n, public ?Closure $f = null) {} public function __destruct() { echo "  ~{$this->n}\n"; if ($this->f) { ($this->f)(); } } }
echo "shrink in foreach\n";
$a = SplFixedArray::fromArray(range(1, 6));
foreach ($a as $k => $v) { echo "  $k => $v\n"; if ($k === 1) { $a->setSize(3); } }
echo "grow in foreach\n";
foreach ($a as $k => $v) { echo "  $k => ", var_export($v, true), "\n"; if ($k === 1) { $a->setSize(5); $a[4] = 'new'; } }
echo "clear in foreach\n";
foreach ($a as $k => $v) { echo "  $k\n"; $a->setSize(0); }
echo "writes in foreach\n";
$a->setSize(3);
foreach ($a as $k => $v) { echo "  $k => ", var_export($v, true), "\n"; if ($k < 2) { $a[$k + 1] = $k * 10; } $a[$k] = 'gone'; }
echo "nested foreach\n";
foreach ($a as $x => $_) { foreach ($a as $y => $_) { echo " $x$y"; } }
echo "\ndestroyed array in foreach\n";
$b = SplFixedArray::fromArray([new D('b0'), new D('b1')]);
foreach ($b as $k => $v) { echo "  $k {$v->n}\n"; unset($b); }
unset($v);
echo "order of a shrink\n";
$c = SplFixedArray::fromArray([new D('c0'), new D('c1'), new D('c2'), new D('c3')]);
$c->setSize(1);
echo "size ", $c->getSize(), "\n";
echo "order of a clear\n";
$c->setSize(4); for ($i = 1; $i < 4; $i++) { $c[$i] = new D("n$i"); }
$c->setSize(0);
echo "size ", $c->getSize(), "\n";
echo "destructor resizes\n";
$d = new SplFixedArray(4);
$d[1] = new D('grow', function () use (&$d) { echo '  sees ', $d->getSize(), "\n"; $d->setSize(6); echo '  still ', $d->getSize(), "\n"; });
$d[2] = new D('shrink', function () use (&$d) { $d->setSize(2); });
$d->setSize(1);
echo 'size ', $d->getSize(), "\n"; var_dump($d->toArray());
echo "destructor resizes on assignment\n";
$d->setSize(3);
$d[2] = new D('assigned', function () use (&$d) { echo '  sees ', var_export($d[2], true), "\n"; $d->setSize(1); });
$d[2] = 'next';
var_dump($d->toArray());
echo "destructor resizes on unset\n";
$d[0] = new D('unset', function () use (&$d) { $d->setSize(2); $d[1] = 'x'; });
unset($d[0]);
var_dump($d->toArray());
echo "destructor resizes on offsetSet\n";
$d->offsetSet(0, new D('method', function () use (&$d) { $d->setSize(0); }));
$d->offsetSet(0, 1);
var_dump($d->toArray());
echo "destructor throws\n";
$e = SplFixedArray::fromArray([1, new D('t1', function () { throw new Exception('one'); }), new D('t2', function () { throw new Exception('two'); })]);
try { $e->setSize(1); } catch (Exception $x) { echo '  ', $x->getMessage(), ' after ', $x->getPrevious()?->getMessage(), "\n"; }
echo 'size ', $e->getSize(), "\n";
$e->setSize(2); echo 'size ', $e->getSize(), "\n";
echo "nested containers\n";
$n = SplFixedArray::fromArray([1, [new D('in array')], SplFixedArray::fromArray([new D('in fixed')])]);
$n->setSize(1);
echo "done\n";
unset($n, $e, $d, $c);
echo "end\n";
