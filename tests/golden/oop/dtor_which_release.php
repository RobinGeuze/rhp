<?php
// Which release destructs: the destructor runs at the release that drops the
// last reference, however deep the object sits in what goes and however many
// other objects with a destructor are alive.
class D
{
    public $x;
    public function __construct(public string $n, $x = null) { $this->x = $x; }
    public function __destruct() { echo "[$this->n]"; }
}
class P { public $a; public $b; public function __construct($a = null, $b = null) { $this->a = $a; $this->b = $b; }
    public function me() { return $this; } public function id($v) { return $v; } }
function line(string $s) { echo " $s\n"; }

function cases(string $title): void
{
    echo "== $title\n";
    $d = new D('var'); $d = null; line('overwritten');
    $d = new D('unset'); unset($d); line('unset');
    new D('unused'); line('unused new');
    $a = [new D('elem')]; $a = null; line('in an array');
    $a = ['k' => ['j' => [new D('deep')]]]; $a = 1; line('deep in arrays');
    $p = new P(new P(new D('prop'))); $p = 'x'; line('deep in objects');
    // The same object twice in what goes; and shared parents.
    $d = new D('twice'); $a = [$d, $d]; $d = null; line('not yet'); $a = null; line('both at once');
    $q = new P(new D('diamond')); $p = new P($q, $q); $q = null; line('not yet'); $p = null; line('diamond gone');
    $d = new D('two holders'); $a = [$d]; $b = [$d]; $d = null; $a = null; line('one left'); $b = null; line('none');
    // References.
    $d = new D('ref'); $r = &$d; unset($d); line('alias left'); unset($r); line('alias gone');
    $d = new D('through ref'); $r = &$d; $r = null; line('written through'); unset($r, $d);
    $a = [new D('elem ref')]; $r = &$a[0]; $a = null; line('held by the reference'); $r = null; line('now');
    // Closures.
    $d = new D('captured'); $f = function () use ($d) { return $d->n; }; $d = null; echo $f(); line('still'); $f = null; line('closure gone');
    $d = new D('bound', null); $f = (fn() => $this->n)->bindTo($d, D::class); $d = null; echo $f(); $f = null; line('bound this');
    $f = (new P(new D('fcc')))->me(...); $f(); line('callable kept'); $f = null; line('callable gone');
    // Calls: locals, arguments, results.
    (function () { $l = new D('local'); $m = [$l]; echo 'body'; })(); line('locals');
    $f = function ($x) { $x = null; echo 'inner'; }; $f(new D('arg')); line('argument');
    $f = function () { return new D('result'); }; $f(); line('unused result');
    $n = $f()->n; line("result's property $n");
    (new P)->id(new D('through call')); line('method result');
    $f = function (...$v) { return count($v); }; $f(new D('v1'), new D('v2')); line('variadic');
    $f = function () { return func_num_args(); }; $f(1, new D('extra')); line('extra argument');
    // Builtins.
    count([new D('count')]); line('builtin argument');
    $a = [new D('pop'), new D('shift'), new D('splice'), 4];
    array_shift($a); line('array_shift'); array_splice($a, 1, 1); line('array_splice'); $a = array_slice($a, 1); line('array_slice');
    $a = [new D('m1'), new D('m2')]; array_map(fn($x) => null, $a); line('array_map'); $a = array_filter($a, fn($x) => $x->n === 'm2'); line('array_filter');
    usort($a, fn($x, $y) => 0); settype($a, 'integer'); line('settype');
    $a = new SplObjectStorage; $a[new D('storage')] = 1; $a = null; line('SplObjectStorage');
    $a = new ArrayObject([new D('ao')]); $a[0] = 1; line('ArrayObject'); $a = null;
    $w = new WeakMap; $k = new P; $w[$k] = new D('weakmap'); $k = null; line('WeakMap key');
    // Properties and elements.
    $p = new P(new D('p1')); $p->a = new D('p2'); line('property assigned'); unset($p->a); line('property unset');
    $a = [new D('e1')]; $a[0] = 2; line('element assigned'); $a = [new D('e2')]; unset($a[0]); line('element unset');
    // Several at once, and one whose destructor frees another.
    $a = [new D('o1'), new D('o2'), new D('o3'), new D('o4'), new D('o5'), new D('o6')]; $a = null; line('six');
    $d = new D('outer', new D('inner', [new D('innermost')])); $d = null; line('nested');
    // Generators.
    $g = (function () { $l = new D('gen local'); yield 1; yield 2; })(); $g->current(); $g = null; line('generator');
    $g = (function ($x) { yield 1; yield $x; })(new D('gen arg')); $g->current(); line('suspended'); $g = null; line('generator arg');
    foreach ([new D('f1'), new D('f2')] as $v) { echo $v->n; } $v = null; line('foreach');
    // Exceptions.
    try { $l = new D('thrown over'); (function () { $i = new D('unwound'); throw new Exception('e'); })(); } catch (Exception $e) { echo 'caught'; }
    $e = null; $l = null; line('exception');
    $s = 'str' . (new D('operand'))->n; line('operand');
    $x = [1, 2, new D('list')]; [$one] = $x; $x = null; line('list');
    static $st; $st = new D('static'); $st = null; line('static variable');
}

cases('none alive');
$one = new D('one');
cases('one alive');
$live = [];
for ($i = 0; $i < 300; $i++) { $live[] = new class { public $p; function __destruct() { $GLOBALS['n']++; } }; }
$n = 0;
cases('300 alive');
echo "$n\n";
$live = null;
echo "$n\n";
$one = null;
echo "\nend\n";
