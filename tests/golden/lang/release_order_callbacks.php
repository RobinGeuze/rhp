<?php
// When objects go: callbacks.
class D { public $a=[]; public $p; function __construct(public $n, ...$h){ $this->p=$h; } function __destruct(){echo "~{$this->n}\n";} function __toString(){return "$this->n";} function __get($n) { return new D("g$n"); } function id($x) { return $x; } static function st($x) { return $x; } }
function d($n, ...$h){ return new D($n, ...$h); }
function t($n){ echo "-- $n\n"; }
class It implements Iterator { public $i=0; function __construct(){} function __destruct(){echo "~It\n";} function current():mixed { return d("c$this->i"); } function key():mixed { return d("k$this->i"); } function next():void { $this->i++; } function rewind():void { $this->i=0; } function valid():bool { return $this->i<2; } }
t(1); foreach (new It as $k => $v) { echo "body\n"; } unset($k, $v);
t(2); foreach (new It as $v) { echo "body\n"; break; } unset($v);
t(3); $x = iterator_apply($i = new It, function() { echo "ap\n"; return true; }); unset($i);
t(4); echo d('a')->foo->n, "\n"; $x = d('a')->foo->bar; $x = null;
t(5); $x = [d('a')->n => d('b')]; $x = null;
t(6); try { throw d2(); } catch (Exception $e) { } function d2() { $z = d('z'); return new class(d('in')) extends Exception { function __construct(public $q) { parent::__construct('x'); } function __destruct() { echo "~ex\n"; } }; } unset($e);
t(7); function dflt($a = new D('def'), $b = new D('def2')) { echo "in\n"; } dflt(); dflt(d('given')); dflt(b: d('n'));
t(8); $f = fn($x) => d('ret')->id($x); $y = $f(d('arg')); echo "back\n"; $y = null;
t(9); class P { public function __construct(private D $d) {} function with($d) { $c = clone $this; $c->d = $d; return $c; } } $p = new P(d('p1')); $p = $p->with(d('p2'))->with(d('p3')); echo "w\n"; $p = null;
t(10); class Hk { public $v { set { $this->v = $value; echo "set\n"; } get => $this->v; } } $h = new Hk; $h->v = d('h1'); $h->v = d('h2'); $h = null;
t(11); $s = 5; $s = d('conv') . $s; $arr = [d('s1'), d('s2')]; echo implode(',', $arr), "\n"; echo implode(',', [d('i1'), d('i2')]), "\n"; $arr = null;
t(12); $x = d('k') |> (fn($q) => $q->n) |> strtoupper(...); echo $x, "\n";
t(14); $w = [d('w1'), d('w2')]; array_walk($w, function(&$v, $k) { $v = $k; }); echo "walked\n"; $r = array_reduce([1,2], fn($c, $i) => d("r$i")); $r = null;
t(15); $a = ['x' => ['y' => d('deep')]]; $b = $a; $a['x']['y'] = 1; echo "cow\n"; unset($b['x']); echo "gone\n";
t(16); function &rf(array &$a) { return $a[0]; } $z = [d('r0')]; $ref = &rf($z); $ref = 1; echo "refd\n";
t(17); static fn() => 1; $o = d('self'); $o->a[] = $o; unset($o); gc_collect_cycles(); echo "gc\n";
t(18); $q = new ArrayObject([d('ao')]); foreach ($q as $v); unset($v); $q[0] = d('ao2'); $q->exchangeArray([]); echo "ex\n";
t(19); $m = new WeakMap; $k = d('key'); $m[$k] = d('val'); unset($k); echo count($m), "\n";
t(20); $g = (function() { $r = yield d('g1'); echo "got\n"; unset($r); $r = yield d('g2'); return d('gr'); })(); $g->current(); $g->send(d('s1')); $g->next(); $v = $g->getReturn(); unset($g); echo "ug\n"; $v = null;
t(21); $fi = new Fiber(function($a) { $b = Fiber::suspend(d('su')); echo "res\n"; return d('fr'); }); $fi->start(d('fa')); $fi->resume(d('fb')); $x = $fi->getReturn(); $fi = null; $x = null;
t(22); $c = Closure::bind(function() { return d('bnd'); }, d('this'), D::class); $c(); $c = null;
t(23); set_error_handler(function() { echo "eh\n"; return true; }); echo $undef ?: d('ue'), "\n"; $u[d('uk')->n] ?? 1; echo $undef[d('uk')->n], "|\n"; restore_error_handler();
t(24); $sw = d('sw'); switch ($sw->n) { case 'sw': $sw = null; echo "c\n"; } exit(d('st') . "\n");
