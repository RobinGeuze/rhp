<?php
// Clones, copy-on-write of nested values, cycles, views and serialization.
// Object handles are left out.
ob_start(fn($s) => preg_replace('/(\\(\\w+(?:@anonymous[^)]*)?\\))#\\d+/', '$1', $s));
ini_set('display_errors', '0');
class Sub extends SplFixedArray { public $pub = 1; protected $pro = [2]; private $pri = 3; public int $typed; public function __construct(int $n = 0, public string $x = 'x') { parent::__construct($n); } }
class NoCtor extends SplFixedArray { public function __construct() {} }
$a = new SplFixedArray(3);
$a[0] = [1, [2]]; $a[1] = new stdClass; $a[2] = 'str';
$b = clone $a;
$x = $a[0]; $x[1][] = 'changed'; $a[2] .= '!'; $b[0] = 'b'; $b[1]->shared = true; $b->setSize(4);
var_dump($a, $b, $x);
$arr = $a->toArray(); $arr[0][0] = 'copy'; $arr[] = 'more';
var_dump($a[0][0], count($a), $a == $b, $a == new SplFixedArray(3), $a == new Sub(3));
$c = new class(2) extends SplFixedArray { public function __clone() { $this[0] = 'cloned'; } };
$d = clone $c; var_dump($c[0], $d[0]);
$n = new NoCtor; var_dump($n->getSize(), isset($n[0]), $n->setSize(2), $n);
echo "== cycles\n";
class Node { public $a; public function __destruct() { echo "~Node\n"; } }
gc_collect_cycles();
$f = new SplFixedArray(2); $f[0] = $f; unset($f); var_dump(gc_collect_cycles());
$f = new SplFixedArray(2); $f[1] = $o = new Node; $o->a = $f; unset($f, $o); echo "unset\n"; var_dump(gc_collect_cycles());
$f = new Sub(1); $f[0] = [[$f]]; $w = WeakReference::create($f); unset($f); var_dump(gc_collect_cycles(), $w->get());
$f = new SplFixedArray(1); $f[0] = function () use ($f) {}; $w = WeakReference::create($f); $keep = $f[0]; unset($f); var_dump(gc_collect_cycles(), get_class($w->get())); unset($keep); var_dump(gc_collect_cycles(), $w->get());
$f = new SplFixedArray(1); $g = new SplFixedArray(1); $f[0] = $g; $g[0] = $f; $live = $f; unset($f, $g); var_dump(gc_collect_cycles(), $live[0][0] === $live); unset($live); var_dump(gc_collect_cycles());
echo "== views\n";
$s = new Sub(2, 'arg'); $s[0] = 'zero'; $s[1] = [1]; @$s->dyn = 'dynamic';
var_dump($s); print_r($s); var_export($s); echo "\n"; var_dump((array) $s, get_object_vars($s), get_mangled_object_vars($s)); echo json_encode($s), "\n"; var_dump((array) new SplFixedArray, (bool) new SplFixedArray);
echo "== serialize\n";
echo $z = str_replace("\0", '~', serialize($s)), "\n";
$u = unserialize(serialize($s)); var_dump($u, $u->getSize());
var_dump(unserialize('O:13:"SplFixedArray":2:{i:5;s:1:"a";i:0;i:7;}'), unserialize('O:13:"SplFixedArray":0:{}'));
$u->__unserialize(['ignored']); var_dump(count($u));
$v = new SplFixedArray; @$v->a = 1; @$v->b = [2]; @$v->__wakeup(); var_dump($v);
$v->b = 1; @$v->__wakeup(); var_dump(count($v));
$r = new SplFixedArray(2); $r[0] = $r[1] = new stdClass; $q = unserialize(serialize($r)); var_dump($q[0] === $q[1]);
echo "== functions\n";
$i = SplFixedArray::fromArray([3, 1, 2]);
var_dump(iterator_to_array($i), [...$i], array_sum([...$i]), max(...$i), (function () use ($i) { yield from $i; })()->current(), $i instanceof Traversable, is_iterable($i), is_countable($i));
foreach ((new ReflectionClass('SplFixedArray'))->getProperties() as $p) { echo $p->getName(), "\n"; }
echo implode(',', get_class_methods('SplFixedArray')), "\n";
foreach (new IteratorIterator($i) as $k => $e) { echo "$k=>$e "; }
echo implode(' ', array_map(null, $i->toArray())), "\n";
var_dump(new SplFixedArray(1) == new SplFixedArray(2), new SplFixedArray(1) <=> new SplFixedArray(2), new Sub(1) == new Sub(2), new Sub(1) == new Sub(1, 'y'));
