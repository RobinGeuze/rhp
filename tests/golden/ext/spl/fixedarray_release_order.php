<?php
// setSize() destroys one element after the other, with all that each one
// releases, before it goes on.
final class D { public function __construct(public string $n, public ?Closure $f = null) {} public function __destruct() { echo " ~{$this->n}"; if ($this->f) { ($this->f)($this->n); } } }
function d(string $n, ?Closure $f = null): D { return new D($n, $f); }
function shrink(string $what, Closure $make): void { $a = $make(); echo $what, ':'; $a->setSize(1); echo ' | ', $a->getSize(), "\n"; unset($a); }
function clear(string $what, Closure $make): void { $a = $make(); echo $what, ':'; $a->setSize(0); echo ' | ', $a->getSize(), "\n"; }
// The objects are created in another order than they are released in.
$make = function (Closure $wrap): SplFixedArray {
    $first = d('first'); $second = d('second'); $third = d('third');
    $a = new SplFixedArray(4);
    $a[1] = $wrap($third); $a[2] = $second; $a[3] = $wrap($first);
    return $a;
};
$wraps = [
    'plain' => fn($d) => $d,
    'array' => fn($d) => [1, $d],
    'nested array' => fn($d) => [[[$d]]],
    'fixed array' => fn($d) => SplFixedArray::fromArray([$d]),
    'object' => fn($d) => (object) ['d' => $d],
    'closure' => fn($d) => function () use ($d) {},
    'array object' => fn($d) => new ArrayObject([$d]),
    'generator' => function ($d) { $g = (function () use ($d) { yield 1; yield 2; })(); $g->current(); return $g; },
    'weak map value' => function ($d) { static $m; $m ??= new WeakMap(); $o = new stdClass(); $m[$o] = $d; return $o; },
];
foreach ($wraps as $name => $wrap) {
    shrink("shrink, $name", fn() => $make($wrap));
    clear("clear, $name", fn() => $make($wrap));
}
echo "reference\n";
$make2 = function (): SplFixedArray {
    $x = [d('in reference')]; $data = [0, 1, 2]; $data[1] = &$x; $o = d('direct');
    $a = SplFixedArray::fromArray($data); $a[2] = $o;
    return $a;
};
shrink('shrink', $make2);
clear('clear', $make2);
echo "still referenced\n";
$kept = d('kept'); $list = [d('in kept list')];
$a = SplFixedArray::fromArray([0, $kept, $list, d('gone'), $kept, [$list]]);
$a->setSize(1); echo " | cut\n";
unset($list); echo " | list\n"; unset($kept); echo " | kept\n";
echo "destructors write to the array\n";
$f = null;
$write = function ($n) use (&$f) { $f[0] .= "$n,"; };
$young = d('young', $write); $old = null;
$f = new SplFixedArray(4); $f[0] = '';
$f[2] = d('direct', $write); $f[1] = [d('boxed', $write)]; $f[3] = [$young]; unset($young);
$f->setSize(1); echo " | {$f[0]}\n";
echo "destructors throw\n";
$throw = function ($n) { throw new Exception($n); };
$c = d('c', $throw); $b = d('b', $throw);
$t = new SplFixedArray(4); $t[1] = [$b]; $t[2] = $c; $t[3] = [d('d', $throw)]; unset($b, $c);
try { $t->setSize(1); } catch (Exception $e) { for (; $e; $e = $e->getPrevious()) { echo ' ', $e->getMessage(); } }
echo ' | ', $t->getSize(), "\n";
