<?php
declare(strict_types=1);
// Frames, lines and evaluation order of partial applications.
function out(string $s): void { echo preg_replace('~/\S*/~', '', $s), "\n"; }
function v($x) { echo "arg $x\n"; return $x; }
function t($a, $b, $c = 3) {
    out((new Exception)->getTraceAsString());
    return $a;
}
$f = t(
    v(1),
    ?,
    v(2)
);
$f(
    5
);
class K {
    function m($a, $b) { out((new Exception)->getTraceAsString()); }
    static function s($a, ...$b) { out((new Exception)->getTraceAsString()); }
    function __call($n, $a) { out((new Exception)->getTraceAsString()); }
    function mk() { return [$this->m(?, 1), self::s(1, ...), $this->x(?)]; }
}
foreach ((new K)->mk() as $g) { $g(9); }
array_map(t(?, 1), [7]);
$h = $f(?);
$h(8);
try { intdiv(?, '2'); } catch (TypeError $e) { out($e->getMessage() . ' ' . $e->getLine()); }
try { t(?, 1)(); } catch (ArgumentCountError $e) { out($e->getMessage() . ' ' . $e->getLine()); }
try { str_repeat(?, 2)(3); } catch (TypeError $e) { out($e->getMessage() . ' ' . $e->getLine()); }
$fn = function ($x, $y) { return [$this::class, $x, $y]; };
$bound = Closure::bind($fn, new K, K::class);
$q = $bound(?, 2);
echo json_encode($q(1)), "\n";
$q2 = $q->bindTo(new class extends K {});
echo str_contains($q2(1)[0], 'K@anonymous') ? "rebound\n" : "same\n";
echo json_encode($q->call(new K, 4)), "\n";
$i = $bound->__invoke(?, 3);
echo json_encode($i(1)), "\n";
var_dump(is_callable($q), $q instanceof Closure);
$names = [];
foreach ([1, 2] as $n) { $names[] = (new ReflectionFunction(t($n, ?)))->getName(); }
var_dump($names[0] === $names[1]);
$w = WeakReference::create($o = new stdClass);
$held = t($o, ?);
unset($o);
var_dump($w->get() !== null);
unset($held);
var_dump($w->get());
