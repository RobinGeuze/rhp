<?php
// [$object, 'method'](...) enters the method's frame.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D { public $v; function __destruct() { echo "~D\n"; } function m($a = 1, ...$r) { echo __METHOD__, "($a)", count($r), "\n"; $a = 9; return $this; }
 function v() { return 'x'; } private function p() { return 'p'; } function q() { $n = 'p'; return [$this, $n](); }
 function r($n) { return $n ? [$this, 'r']($n - 1) + 1 : 0; } function t(int $i) { var_dump($i); throw new Exception('e'); }
 function refs(&$x) { $x++; } function g() { yield 1; } static function s() { return static::class; } function __call($n, $a) { return $n; } }
$x = 5;
echo [new D, 'v'](), "\n", "after\n";
[new D, 'm']($x, 2, 3); echo "stmt\n";
$r = &$x; [new D, 'm']($r); var_dump($x);
$d = new D; $f = [$d, 'refs']; $f($x); var_dump($x);
var_dump([$d, 'q'](), [$d, 'nope'](), [$d, 's'](), [$d, 'r'](100000));
foreach ([$d, 'g']() as $y) var_dump($y);
try { [$d, 't']('12'); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; }
try { [$d, 't']('zz'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
try { [$d, 't'](); } catch (Error $e) { echo $e->getMessage(), "\n"; }
var_dump([$d, 'v'](a: 1));
