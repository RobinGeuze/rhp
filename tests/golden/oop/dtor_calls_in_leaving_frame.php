<?php
// Destructors that call functions while the frame that held the object is
// still being left: by return, by an exception, by a discarded result, by
// exit from a generator. The calls take frames of their own, which must not
// touch what the leaving frame still holds.
function pad($a, $b, $c, $d) { $x = [$a, $b]; $y = "$c$d"; $z = new stdClass; $z->v = $x; return count($x) . strlen($y); }
function deep($n) { $l = "l$n"; $m = [$n, $l]; return $n ? deep($n - 1) . $m[0] : 'z'; }
class D {
    static $log = [];
    public function __construct(public $n, public $keep = null) {}
    public function __destruct() { self::$log[] = "~{$this->n}:" . pad($this->n, 2, 'abc', $this->n) . deep(4); }
}
function show($what) { echo $what, ': ', implode(' ', D::$log), "\n"; D::$log = []; }

function leave() { $s1 = str_repeat('x', 5); $a = new D('a'); $s2 = [1, [2]]; $b = new D('b', $a); $s3 = 'tail' . strlen($s1); return $s3 . count($s2); }
echo leave(), "\n"; show('return');

function args(D $x, $y, D $z) { $k = [$x, $z]; return pad($x->n, $y, 'k', count($k)); }
echo args(new D('p'), 'q', new D('r')), "\n"; show('arguments');

function giver($n) { $loc = new D("loc$n"); return new D("ret$n", $loc); }
giver(1); show('discarded');
$g = giver(2); show('kept'); $g = null; show('null');
function selfret($o) { return $o; }
selfret(new D('self')); show('discarded argument');

function thrower($d) { $a = new D('ta'); $arr = [$d, 'str' . $d->n]; $b = new D('tb'); inner($arr); }
function inner($x) { $c = new D('inner', $x); $s = "s" . count($x); throw new Exception($s); }
function catcher() { $o = new D('outer'); try { thrower(new D('arg')); } catch (Exception $e) { $m = $e->getMessage(); unset($e); show('caught'); } finally { $f = new D('fin'); $m .= deep(2); } return $m; }
echo catcher(), "\n"; show('after');

function fin() { $a = new D('f1'); try { $b = new D('f2'); return new D('f3', $b); } finally { $a = null; echo deep(3), "\n"; } }
fin(); show('finally');
function fin2() { foreach ([1, 2] as $i) { try { $x = new D("l$i"); continue; } finally { pad(1, 2, 3, 4); } } return 'ok'; }
echo fin2(), "\n"; show('continue');

class DT { function __construct(public $n) {} function __destruct() { pad(1, 2, 3, 4); throw new Exception("from {$this->n}"); } }
function two() { $a = new DT('one'); $b = new DT('two'); $s = str_repeat('y', 3); return $s; }
try { echo two(), "\n"; } catch (Exception $e) { do { echo get_class($e), ' ', $e->getMessage(), "\n"; } while ($e = $e->getPrevious()); }
function twoThrow() { $a = new DT('three'); $b = new D('four'); throw new Exception('body'); }
try { twoThrow(); } catch (Exception $e) { do { echo $e->getMessage(), "\n"; } while ($e = $e->getPrevious()); } show('thrown');

function gen() { $a = new D('g1'); try { yield pad(1, 2, 3, 4); $b = new D('g2'); yield $b; } finally { deep(2); D::$log[] = 'gfin'; } }
function useGen($n) { $l = new D('ul'); foreach (gen() as $k => $v) { if ($k == $n) return is_object($v) ? $v->n : $v; } }
echo useGen(0), "\n"; show('generator 0');
echo useGen(1), "\n"; show('generator 1');

class Node { public $c = []; public $p; function __construct(public $n) {} function add(Node $x): static { $x->p = $this; $this->c[] = $x; return $this; } function __destruct() { D::$log[] = "~N{$this->n}" . deep(1); } }
function cyc($i) { $r = new Node("r$i"); $r->add(new Node("k$i"))->add(new Node("m$i")); return $r->n; }
for ($i = 0; $i < 3; $i++) echo cyc($i), ' '; echo "\n"; show('cycles alive'); gc_collect_cycles(); sort(D::$log); show('collected');

$f = new Fiber(function ($x) { $o = new D('fb'); $y = pad(1, 2, 3, Fiber::suspend(deep(2))); (function () { $q = new D('fbi'); Fiber::suspend('in'); return $q->n; })(); return $y; });
echo $f->start(1), "\n", $f->resume(5), "\n"; $f->resume(); echo $f->getReturn(), "\n"; show('fiber');
$f2 = new Fiber(function () { $o = new D('left'); deep(3); Fiber::suspend(); }); $f2->start(); unset($f2); gc_collect_cycles(); show('fiber dropped');
