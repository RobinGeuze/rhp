<?php
// `.=` extends the string in place on every kind of path (the loops at the
// end take minutes when each append copies), and only when nothing else
// holds it or has a say.
set_error_handler(function ($n, $m) { echo "E: $m\n"; });
class S { function __construct(public $f) {} function __toString(): string { return is_string($this->f) ? $this->f : ($this->f)(); } }
class A {
    public $b = 'b'; public ?A $o = null; public $arr = ['k' => 'v', 'l' => ['m' => 'n']];
    public private(set) string $ps = 'p'; public readonly ?A $ro; public $r;
    public static $st = ['a' => ['b' => 's']];
    function init() { $this->ro = new A; $this->o = new A; return $this; }
    function ps($x) { return $this->ps .= $x; }
}
class H extends A { public string $hk = 'h' { get => "<$this->hk>"; } public string $se = 'e' { set { echo "set $value\n"; $this->se = $value; } } }
class M { private $p = 'x'; public $u; function __get($n) { echo "get $n\n"; return 'g'; } function __set($n, $v) { echo "set $n $v\n"; } }

foreach (['A', 'H'] as $c) {
    $o = (new $c)->init(); $k = $o->o->b;
    var_dump($o->o->b .= 1, $o->o->b .= 'x', $o->ro->b .= 2, $o->arr['l']['m'] .= 3, $o->o->arr['k'] .= true, $o->ps('q'), $o->ps(1.5));
    $copy = clone $o; $arr = $o->arr; $o->arr['l']['m'] .= 'o'; $o->b .= 'c'; $o->b .= 'd';
    try { $o->ps .= 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $o->ro .= 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    var_dump($o, $copy, $arr, $k);
}
$o->hk .= 'i'; $o->se .= 'f'; $o->se .= new S('g'); var_dump($o->hk, $o->se);
$m = new M; $m->p .= 1; $m->nope .= 2; $m->u = 'u'; $m->u .= 3; unset($m->u); $m->u .= 4; var_dump($m);
$d = new stdClass; $d->t = 't'; $d->{'t'} .= 1; $n = 't'; $d->$n .= 2; $d->x .= 3; $d->n = new stdClass; $d->n->s = ''; $d->n->s .= 'z'; $e = clone $d; $d->t .= 4; $d->n->s .= 'y'; var_dump($d, $e);
$z = 'z'; $v = 'z'; $$v .= 1; $q = &$z; $z .= 2; $$v .= 3; $GLOBALS[$v] .= 4; $held = $z; $$v .= $z; var_dump($z, $q, $held);
$a = ['k' => 'a', 'n' => ['m' => 'b']]; $p = &$a['k']; $a['k'] .= 1; $p .= 2; $w = &$a['n']; $a['n']['m'] .= 3; $b = $a; $a['k'] .= 4; $a['n']['m'] .= 5; $a[1.0] = 'f'; $a[1.0] .= 6; var_dump($a, $b);
A::$st['a']['b'] .= 7; A::$st['a']['b'] .= new S('8'); var_dump(A::$st);

echo "-- objects as strings\n";
$z = 'a'; $z .= new S('b'); $y = $z; $z .= new S('c'); var_dump($z, $y);
$z = 'a'; $z .= new S(function () { $GLOBALS['z'] = 'b'; return 'c'; }); var_dump($z);
$z = 'a'; $z .= new S(function () { $GLOBALS['z'] .= 'b'; return 'c'; }); var_dump($z);
$z = ['a']; $z[0] .= new S(function () { $GLOBALS['z'] = ['b']; return 'c'; }); var_dump($z);
$z = ['a']; $z[0] .= new S(function () { $GLOBALS['z'][0] = 'b'; return 'c'; }); var_dump($z);
$z = new stdClass; $z->a = 'a'; var_dump($z->a .= new S(function () { $GLOBALS['z']->a .= 'b'; return 'c'; }), $z->a);
$z->a .= new S(function () { return $GLOBALS['z']->a; }); var_dump($z);
function f() {
    $z = 'a'; $z .= new S(function () use (&$z) { $z .= 'b'; return 'c'; }); var_dump($z);
    $z .= new S(function () use (&$z) { $z = 5; return 'c'; }); var_dump($z);
    try { $z .= new S(function () { throw new Exception('thrown'); }); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    try { $z .= new stdClass; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    var_dump($z);
}
f();

echo "-- loops\n";
$x = str_repeat('y', 25); $str = new S($x);
foreach (['A', 'H'] as $c) {
    $o = (new $c)->init(); $d = new stdClass; $d->t = ''; $r = &$o->r; $r = ''; $l = [new $c]; $a = ['k' => '']; $p = &$a['k']; $z = ''; $s = '';
    for ($i = 0; $i < 300000; $i++) {
        $o->b .= $x; $o->o->b .= $x; $o->ro->arr['k'] .= $x; $o->arr['l']['m'] .= $x; $o->ps($x); $o->r .= $x;
        $d->t .= $x; $l[0]->b .= $x; $a['k'] .= $x; $$v .= $x; $s .= $str; $o->o->ps($x); $l[0]->arr['k'] .= $str;
    }
    var_dump(array_map(strlen(...), [$o->b, $o->o->b, $o->ro->arr['k'], $o->arr['l']['m'], $o->ps, $r, $d->t, $l[0]->b, $p, $z, $s, $o->o->ps, $l[0]->arr['k']]));
    unset($r, $p);
}
