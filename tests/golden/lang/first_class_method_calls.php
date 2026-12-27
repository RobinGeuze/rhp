<?php
// Calls of a method's first-class callable enter the method's frame.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class A { private $n = 0; function __destruct() { echo "~", static::class, "\n"; }
 private function p($x) { return "A::p$x" . static::class; } function mk() { return $this->p(...); } function pair() { return [$this, 'p']; }
 function r($n) { $f = $this->r(...); return $n ? $f($n - 1) + 1 : 0; }
 function t(int ...$i) { throw new Exception(implode(',', $i)); } function ref(&$x) { $x++; } protected function q() { return __METHOD__; } function mq() { return $this->q(...); }
 static function s() { return static::class; } function __call($n, $a) { return "$n!" . count($a); } function g() { yield $this->p(1); } function d($a, $b = 2) { return "$a$b" . func_num_args(); } }
class B extends A { public function p($x) { return "B::p$x"; } protected function q() { return 'Bq'; } }
foreach ([new A, new B] as $o) { $f = $o->mk(); echo $f(1), "\n"; try { echo $o->pair()(2), "\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; } echo $o->mq()(), "\n"; }
unset($o, $f);
echo (new B)->d(...)(1), "\n";
echo "--\n"; $f = (new A)->d(...); echo $f('x', 'y', 'z'), "\n"; $f = null;
$o = new A; echo $o->r(60000), "\n"; try { ($o->t(...))(1, '2'); } catch (Exception $e) { echo $e->getMessage(), "\n", $e->getTraceAsString(), "\n"; } unset($e);
$x = 1; ($o->ref(...))($x); echo $x, "\n"; echo $o->s(...)(), $o->nope(...)(1, 2), "\n"; foreach (($o->g(...))() as $v) echo $v, "\n";
echo ($o->d(...))(b: 5, a: 4), "\n"; try { ($o->d(...))(); } catch (Error $e) { echo $e->getMessage(), "\n"; } unset($e);
$w = function () { return $this->p(3); }; echo Closure::bind($w, $o, A::class)(), "\n"; echo "end\n";
