<?php
// array_map(f(...), $a) is a loop: no array_map() frame, php's own TypeError.
namespace N;
use function strtoupper as up;
function dbg($x) { $t = debug_backtrace(); foreach ($t as $f) echo preg_replace('~/\S*/~', '', $f['function']), ':', $f['line'] ?? '?', ' '; echo "\n"; return $x; }
function byref(&$x) { $x++; return $x; }
class D { function __construct(public $n) {} function __destruct() { echo "~{$this->n}\n"; }
 static function s($x) { return static::class . $x; } static function mk($x) { return new D($x); } }
class E extends D { static function t() { return \array_map(parent::s(...), [1]) + \array_map(static::s(...), [2, 3]) + \array_map(self::s(...), [1,2,3,4]); } }
function show($f) { try { var_dump($f()); } catch (\Throwable $e) { echo get_class($e), ': ', $e->getMessage(), ' @', $e->getLine(), "\n", preg_replace('~/\S*/~', '', $e->getTraceAsString()), "\n"; } }
show(fn() => \array_map(dbg(...), ['a' => 1, 5 => 2, 'x' => null]));
show(fn() => \array_map(
    dbg(...),
    [1,
     2]
));
show(fn() => \array_map(
    D::s(...),
    [1,
     dbg(2)]
));
show(function () { $f = 'N\dbg'; return \array_map(
    $f
    (...),
    [1,
     dbg(2)]
); });
show(fn() => \array_map(byref(...), [1, 2]));
show(fn() => \array_map(up(...), 'x' . rand(1, 1)));
show(fn() => \array_map(up(...), ['x', []]));
show(fn() => \array_map(nope(...), []));
show(fn() => \array_map(nope(...), [1]));
show(fn() => \array_map(Nope::x(...), [1]));
foreach ([1, 1.5, true, false, null, 'str', new \stdClass, new class extends D { function __construct() {} function __destruct() {} }, new class {}, (function () { $f = fopen('php://memory', 'r'); fclose($f); return $f; })(), fn() => 1] as $v)
  show(fn() => \array_map(
     up(...), $v));
show(function () { return \array_map(up(...), $undef); });
show(function () { $a = [1,2,3]; $f = function ($x) use (&$a) { $a[] = $x; return $x * 2; }; $r = \array_map($f(...), $a); return [$r, $a]; });
show(E::t(...));
show(function () { foreach (\array_map(D::mk(...), [1, 2]) as $d) { echo $d->n, "\n"; } $d = null; echo "end\n"; });
show(function () { $c = 'N\D'; $m = 's'; return [\array_map($c::$m(...), [1,2]), \array_map((new D(9))::{'s'}(...), [7]), \array_map([D::class, 's'](...), [3])]; });
show(function () { $o = new D(5); return \array_map($o->s(...), [1]); });
show(function () { $r = &$q; $q = 3; $a = [&$q, 4]; return \array_map(\intval(...), $a); });
show(function () { return \array_map(\array_sum(...), \array_map(\array_reverse(...), [[1,2],[3]])); });
show(function () { try { return \array_map((function ($x) { throw new \Exception("e$x"); })(...), [1]); } catch (\Exception $e) { return $e->getMessage(); } });
show(function () { return array_map(dbg(...), [1]); });
function g() { $x = \array_map((yield 1)(...), [yield 2]); var_dump($x); }
$g = g(); $g->current(); $g->send('strrev'); $g->send('abc');
var_dump(\array_map('N\dbg'(...), [1]), \array_map(\assert(...), [1]));
