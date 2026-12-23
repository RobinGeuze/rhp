<?php
// The first write to a declared typed property, and what stands in its way:
// conversions, other types, __set after unset(), readonly, visibility,
// lazy objects, clones and references.
function t(callable $f) { try { $f(); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
const MODE = '';
require __DIR__ . '/prop_first_write.inc';
// by name, over set values
class N {
    public int $i; public float $f; public ?string $s; public int|string $u; public ?A $a; public bool $b; public $un;
    function fill($i, $f, $s, $u, $a, $b) { $r = [$this->i = $i, $this->f = $f, $this->s = $s, $this->u = $u, $this->a = $a, $this->b = $b, $this->un = $i]; var_dump($r[0], $r[1], $r[5]); return $this; }
}
$n = new N; $n->fill(1, 2, 'x', 3, new A, false); $n->fill('4', '1.5', null, 'y', null, 1); $n->fill(7, 7, 'z', 1, new B, true); var_dump($n);
t(fn() => $n->fill(1, 2, 'x', [], null, true));
t(fn() => $n->fill(1, 2, 'x', 1, new S, true));
var_dump($n->u, $n->a);

// promoted
class Pr { function __construct(public int $i, public readonly int $r, protected ?string $s = null, private ?Pr $p = null, public float $f = 1) {} }
var_dump(new Pr(1, 2), new Pr('3', 4.0, 's', new Pr(1, 1), 5));
t(function () { $p = new Pr(1, 2); $p->i = 'x'; });
t(function () { $p = new Pr(1, 2); $p->r = 2; });
t(function () { $p = new Pr(1, 2); $p->__construct(5, 6); });

// __set: not for an uninitialized slot, but after unset()
class M {
    public int $i; public $u; private int $hid;
    function __set($n, $v) { echo "__set($n) "; $this->$n = $v; }
    function __get($n) { echo "__get($n) "; return 1; }
    function un() { unset($this->i, $this->u); return $this; }
    function put($v) { $this->i = $v; $this->u = $v; $this->hid = $v; return $this; }
}
$m = new M; $m->i = 1; $m->u = 2; $m->hid = 3; var_dump($m);
$m = (new M)->un(); $m->i = 1; $m->u = 2; var_dump($m); $m->un(); $m->put(4); var_dump($m); $m->i = 5; echo "\n";
$c = (new M)->un(); $c2 = clone $c; $c2->i = 9; $c2->put(3); var_dump($c2);
class NoSet { public int $i; public $u = 1; } $x = new NoSet; unset($x->i, $x->u); $x->i = 1; $x->u = 2; var_dump($x);

// readonly and set visibility
class R {
    public readonly int $a; protected readonly array $b; public private(set) int $c; public protected(set) string $d;
    function init($v) { $this->a = $v; $this->c = $v; $this->d = "$v"; return $this; }
    function arr() { $this->b = [1]; $this->b[] = 2; }
    function __clone() { $this->a = 50; }
}
class RC extends R { function child($v) { $this->a = $v; } function c($v) { $this->c = $v; } }
t(function () { $r = new R; $r->a = 1; });
t(function () { $r = new R; $r->c = 1; });
t(function () { $r = new R; $r->d = 'x'; });
t(function () { $r = (new R)->init(1); var_dump($r); $r->init(2); });
t(function () { (new R)->arr(); });
t(function () { $r = new RC; $r->child(3); var_dump($r->a); $r->child(4); });
t(function () { $r = new RC; $r->c(3); });
t(function () { $r = (new R)->init(1); $c = clone $r; var_dump($c->a, $r->a); $c->init(3); });
t(function () { $r = new R; $c = clone $r; var_dump($c->a); $c->init(3); });
class CW { function __construct(public readonly int $a, public readonly int $b) {} function with($a) { return clone($this, ['a' => $a]); } }
t(function () { $r = (new CW(1, 2))->with(7); var_dump($r); (fn() => $this->a = 8)->call($r); });
class CS { public readonly int $x; public int $h { set(int $v) { $this->h = $v; $this->x = $v; } }
    function w() { return clone($this, ['h' => 3, 'x' => 4]); } }
t(fn() => var_dump((new CS)->w()));

// scope: a parent's private slot
class PP { private int $p; function setP($v) { $this->p = $v; } function getP() { return $this->p; } }
class CC extends PP { public string $p; }
$c = new CC; $c->setP(1); $c->p = 'child'; $c->setP(2); var_dump($c->p, $c->getP());

// references
$n = new N; $n->i = 1; $r = &$n->i; $n->i = 2; var_dump($r); t(function () use ($n) { $n->i = 'x'; }); $n->i = '3'; var_dump($r);
$v = 5; $w = &$v; $n = new N; $n->i = $v; $v = 6; $n->un = $w; $w = 7; var_dump($n->i, $n->un);

// lazy objects
$rc = new ReflectionClass(N::class);
$g = $rc->newLazyGhost(function ($o) { echo "init "; $o->i = 1; $o->b = true; }); $g->i = 5; $g->f = 2.5; var_dump($g);
$g = $rc->newLazyProxy(function ($o) { echo "init "; $r = new N; $r->i = 1; return $r; }); $g->i = 5; $g->s = 'x'; $g->i = 6; var_dump($g);
$g = $rc->newLazyGhost(function ($o) { echo "init "; }); $rc->getProperty('i')->setRawValueWithoutLazyInitialization($g, 1); $g->i = 2; echo "still lazy "; $g->u = 3; echo "\n";

// a destructor on the replaced value, and an object writing itself
class D { public ?D $d; public $v; function __construct(public string $n) {} function __destruct() { echo "~{$this->n} "; } }
$d = new D('a'); $d->d = new D('b'); $d->d = null; echo "b gone\n"; $d->v = new D('c'); $d->v = 1; echo "c gone\n"; $d->d = $d; $d->d = null; echo "a here\n"; $d = null; echo "a gone\n";
