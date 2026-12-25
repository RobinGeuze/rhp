<?php
// The parameters of a generator are done when it is called: defaults are
// evaluated then, and what they throw comes from the call.
class Bar { static $n = 0; public $i; function __construct() { $this->i = ++self::$n; echo "Bar{$this->i} "; } }
class C { const A = 5; static function f($a = new Bar, $b = self::A * 2, $c = X) { echo "body "; yield $a; } }
$g = C::f(1, 2, 3); echo "k1\n"; try { $g = C::f(); } catch (Error $e) { echo $e->getMessage(), "\n"; } define('X', 1); $g = C::f(); echo "k2\n"; foreach ($g as $v) echo $v->i, "\n"; $g = null;
function g($a = new Bar, ...$r) { yield $a; } $x = g(); echo "k3\n"; $x = null;
$f = function ($a = new Bar) { yield 1; }; $f(); echo "k4\n"; $h = fn($a = new Bar) => yield 1; $h(); echo "k5\n";
array_map($f, []); call_user_func($f); echo "k6\n"; iterator_to_array(g()); echo "k7\n";
class I implements IteratorAggregate { function getIterator($q = new Bar): Iterator { yield 1; } } foreach (new I as $z) echo $z, "k8\n";
class P { public $p { get { yield 1; } } function __get($n) { yield $n; } function __call($n, $a) { yield $n; } function __invoke($x = new Bar) { yield 1; } } $p = new P; $p(); echo "k9\n";
(new ReflectionFunction('g'))->invoke(); echo "k10\n"; $c = g(...); $c(); echo "k11\n"; $c(r: 1); echo "k12\n"; g(...['b' => 1]); echo "k13\n";
class Foo { function __construct() { echo implode(',', array_map(fn($f) => ($f['class'] ?? '') . $f['function'] . ':' . $f['line'], debug_backtrace())), ' '; } function __destruct() { echo "~Foo "; } }
function gg($z = 1,
  $a = new Foo,
  $b = new Foo)
{
  var_dump(func_num_args(), func_get_args());
  yield $a;
  yield 2;
}
$g = gg(3); echo "\n"; $r = new ReflectionGenerator($g); var_dump($r->getExecutingLine()); echo count($r->getTrace()), "\n"; print_r(array_column($r->getTrace(), 'args'));
var_dump($g); foreach ($g as $v) { echo $r->getExecutingLine(), "\n"; } $v = $r = null; $g = null; echo "gone\n";
$g = gg(); $g = null; echo "gone2\n"; gg(); echo "gone3\n";
class T { function __construct() { throw new Exception('t'); } } function h($a = new Foo, $b = new T) { yield 1; } try { h(); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; $e = null; }
function w($a = new Foo) { try { yield 1; } finally { echo "fin "; } } $x = w(); $x = null; echo "gone4\n"; $x = w(); $x->current(); $x = null; echo "gone5\n";
function &rr(&$q, $a = new Foo) { yield $q; } $q = 1; foreach (rr($q) as &$n) $n = 5; unset($n); echo $q, "\n";
function s($a = new Foo) { static $n = 0; $n++; yield $n; } foreach (s() as $n) echo $n; foreach (s() as $n) echo $n; echo "\n";
function inner($a = new Foo) { yield 1; yield 2; return 3; } function outer($b = PHP_INT_SIZE) { $r = yield from inner(); echo "r$r"; } foreach (outer() as $k => $v) echo "$k=>$v "; echo "\n";
$f = new Fiber(function () { foreach (inner() as $v) Fiber::suspend($v); }); echo $f->start(); echo $f->resume(); $f->resume(); echo "\n";
echo implode(',', iterator_to_array((function ($a = new Foo) { yield from [1, 2]; })())), "\n";
