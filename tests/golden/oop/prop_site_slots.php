<?php
// What a declared slot holds may change between two uses of one instruction.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class P {
    public $u = 'untyped';
    public int $i = 1;
    public ?string $s = 's';
    public float $f = 1.5;
    public int|string $is = 1;
    public ?Node $n = null;
    public self $me;
    public iterable $it = [];
    public bool $b = false;
    public false|int $fi = false;
    public mixed $m = null;
    public readonly array $ro;
    public private(set) int $ps = 1;
    public protected(set) string $pt = 'pt';
    function init($v) { $this->ro = $v; }
    function ps($v) { $this->ps = $v; }
    function __get($n) { echo "[get $n]"; return "magic $n"; }
    function __set($n, $v) { echo "[set $n]"; }
}
class P2 extends P { function init2($v) { $this->ro = $v; } function pt($v) { $this->pt = $v; $this->ps = 1; } }
class Node {} class Leaf extends Node {} class Other {}
function show($f) {
    try { $r = $f(); echo is_object($r) ? get_class($r) : var_export($r, true), "\n"; }
    catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
function ru($o) { return $o->u; }
function wu($o, $v) { $o->u = $v; return $o->u; }

// Unset, then served by __get; set again (through __set); a reference.
$o = new P;
for ($k = 0; $k < 6; $k++) {
    show(fn () => ru($o));
    if ($k == 1) unset($o->u);
    if ($k == 2) show(fn () => wu($o, 'back'));
    if ($k == 3) { $o = new P; $ref = &$o->u; $ref = 'by ref'; }
    if ($k == 4) { $ref = 'again'; show(fn () => wu($o, 'through')); echo $ref, "\n"; }
}
unset($ref);
show(fn () => wu($o, 'plain'));

// A typed property unset and uninitialized.
$o = new P;
$me = fn ($o) => $o->me;
show(fn () => $me($o));
$o->me = $o;
show(fn () => $me($o));
unset($o->me);
show(fn () => $me($o));

// Typed writes at one instruction each.
$w = [
    'i' => fn ($o, $v) => $o->i = $v, 's' => fn ($o, $v) => $o->s = $v, 'f' => fn ($o, $v) => $o->f = $v,
    'is' => fn ($o, $v) => $o->is = $v, 'n' => fn ($o, $v) => $o->n = $v, 'me' => fn ($o, $v) => $o->me = $v,
    'it' => fn ($o, $v) => $o->it = $v, 'b' => fn ($o, $v) => $o->b = $v, 'fi' => fn ($o, $v) => $o->fi = $v,
    'm' => fn ($o, $v) => $o->m = $v,
];
$o = new P2;
foreach ($w as $name => $f) {
    foreach ([1, 7, '12', 'x', 2.5, 3.0, null, true, false, [1], new Node, new Leaf, new Other, new P2, new ArrayObject, new Leaf, 1] as $v) {
        echo $name, ' = ', is_object($v) ? get_class($v) : json_encode($v), ': ';
        show(fn () => $f($o, $v));
    }
    echo $name, ' is now ', get_debug_type($o->$name), "\n";
}

// Readonly and set visibility.
for ($k = 0; $k < 3; $k++) {
    $o = new P;
    show(function () use ($o) { $o->init([1]); return $o->ro; });
    show(function () use ($o) { $o->init([2]); return $o->ro; });
    show(function () use ($o) { $o->ps(5); return $o->ps; });
    show(function () use ($o) { $o->ps = 6; });
    show(function () use ($o) { $o->ps('no'); });
    $o = new P2;
    show(function () use ($o) { $o->init2([1]); return $o->ro; });
    show(function () use ($o) { $o->init2([2]); return $o->ro; });
    show(function () use ($o) { $o->pt('x'); return $o->pt; });
    show(function () use ($o) { return $o->pt; });
    show(function () use ($o) { $o->pt = 'y'; });
}
// A clone may write a readonly property once more.
class W {
    public function __construct(public readonly int $a, public readonly array $b = []) {}
    function put($v) { $this->a = $v; }
    function __clone() { $this->put(9); try { $this->put(10); } catch (Error $e) { echo $e->getMessage(), "\n"; } }
}
foreach ([1, 2] as $n) {
    $x = new W($n, [$n]);
    try { $x->put(3); } catch (Error $e) { echo $e->getMessage(), "\n"; }
    $y = clone $x;
    echo $x->a, $y->a, "\n";
    try { $y->put(3); } catch (Error $e) { echo $e->getMessage(), "\n"; }
}

// Compound writes at one instruction.
function up($o) { $o->i++; ++$o->i; $o->i += 2; $o->s .= 'x'; $o->it[] = $o->i; $o->it['k'] = 1; $o->u .= 'y'; return [$o->i, $o->s, $o->it, $o->u]; }
class Q { public $i = 'a'; public $s = 5; public $it = null; public $u; }
class V { private $d = ['i' => 1, 's' => 's', 'it' => [], 'u' => 'u']; function __get($n) { return $this->d[$n]; } function __set($n, $v) { $this->d[$n] = $v; } }
class RO { public readonly int $i; public $s, $it, $u; function __construct() { $this->i = 1; } }
$max = new P; $max->i = PHP_INT_MAX;
$pr = new P; $r2 = &$pr->i;
foreach ([new P, new Q, new P, $pr, new V, $max, new RO, new P2, new stdClass, new P] as $o) {
    show(fn () => up($o));
}
echo $r2, "\n";
foreach (['i', 's', 'u', 'i'] as $name) { $o = new Q; $o->$name .= 'dyn'; $o->$name[0] = 'Z'; echo json_encode($o), "\n"; }
