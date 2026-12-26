<?php
// When objects go: expressions.
class D implements IteratorAggregate, Countable, JsonSerializable { public $a=[]; public $p; function __construct(public $n, ...$h){ $this->p=$h; } function __destruct(){echo "~{$this->n}\n";} function __toString(){return "$this->n";}
 function getIterator(): Iterator { return new ArrayIterator([new D($this->n.'1'), new D($this->n.'2')]); } function count(): int { return 2; } function jsonSerialize(): mixed { return [$this->n === 'js' ? 1 : new D('js')]; } function __invoke($x=null){ return new D('inv'); } static function mk($n){ return new D($n);} function me(){ return $this; } function __call($n,$a){ return $a[0] ?? null; } }
function d($n, ...$h){ return new D($n, ...$h); }
function t($n){ echo "-- $n\n"; }
t(1); foreach (d('it') as $k => $v) { echo $v, "\n"; } unset($v);
t(2); echo count(d('c')), json_encode(d('j')), "\n";
t(3); $x = d('i')(d('arg')); $x = null;
t(4); d('ch')->me()->me(); echo d('e')->me()->n, "\n";
t(5); $x = [d('a'), d('b'), d('c')]; $y = array_map(fn($q) => $q->n, $x); $x = array_filter($x, fn($q) => $q->n !== 'b'); echo "f\n"; $x = null;
t(6); $x = [d('a'), d('b'), d('c')]; array_pop($x); array_shift($x); array_splice($x, 0, 1); echo "done\n";
t(7); $x = [3=>d('3'), 1=>d('1')]; ksort($x); $x = array_values($x); $x[0] = d('n'); $x = null;
t(8); $f = function() { static $s; $s = d('st'); return d('r'); }; $f(); $f(); unset($f);
t(9); $o = d('par', d('ch1'), d('ch2')); $o = null;
t(10); $a = d('A'); $b = d('B'); [$a, $b] = [$b, $a]; $a = null; $b = null;
t(11); $a = d('A'); $a = d('A2'); $a = null;
t(12); function g() { $l = d('loc'); try { yield d('y1'); yield d('y2'); } finally { echo "fin\n"; } } foreach (g() as $z) { echo "b\n"; break; } unset($z);
t(13); function e1($p) { $l = d('l'); throw new Exception('m'); } try { e1(d('p')); } catch (Exception $e) { echo "c\n"; } $e = null;
t(14); $c = d('orig'); $e = clone $c; $e->n = 'clone'; $c = null; $e = null;
t(15); echo d('x') . d('y') . "\n"; echo "{$x}", d('z'), "\n";
t(16); $r = d('m')->foo(d('arg')); $r = null;
t(17); $s = 'mk'; D::$s(d('q')); D::mk('w')->n;
t(18); compact('s'); extract(['ex' => d('ex')]); $ex = 1; 
t(19); $arr = ['k' => d('v')]; unset($arr['k']); $arr['k'] = d('v2'); $arr = [] + $arr; $arr = [...$arr, d('sp')]; $arr = null;
t(21); $q = new SplQueue; $q[] = d('q1'); $q->push(d('q2')); $q->dequeue(); $q = null; $h = new SplObjectStorage; $h->offsetSet(d('h'), d('hd')); $h = null; $fa = SplFixedArray::fromArray([d('f1'), d('f2')]); $fa[0] = null; $fa = null; $hp = new SplMinHeap; $hp->insert(d('hp')); $hp->extract(); $hp = null;
t(22); $l = iterator_to_array(d('ita')); $l = null;
t(23); $m = match(true) { d('m1')->n === 'x' => 1, d('m2')->n === 'm2' => d('res'), }; $m = null;
t(24); if (d('if')) { echo "in\n"; } while (d('wh')->n && !isset($once)) { $once = 1; echo "loop\n"; }
t(25); $x = d('t1') ? d('t2') : 0; $x = d('n1') ?? 1; $x = null;
t(26); return d('last');
