<?php
// Element writes on plain arrays, and every shape around them that needs
// more than finding the slot: shared arrays, references, keys that convert
// or warn, destructors, by-reference iteration and the order of evaluation.
set_error_handler(function ($no, $msg) { echo "[$msg]\n"; return true; });
function show($label, $v) { echo $label, ': ', json_encode($v), "\n"; }

class D { function __construct(public string $n) {} function __destruct() { echo "~{$this->n} "; } }
class P {
    public $a = [1, 2, 3]; public array $t = ['k' => ['j' => 1]]; private $priv = ['x' => 1];
    protected ?array $n = null; public $s = 'abc'; public private(set) array $ps = [1];
    public static $st = [1, 2]; public static array $ts = ['a' => ['b' => 1]]; public static ?int $ti = 1;
    public private(set) static array $pst = [1];
    public readonly array $ro;
    public array $hooked = [1] { get { echo "get "; return $this->hooked; } }
    function __construct() { $this->ro = [1]; }
    function set($k, $v) { $this->a[$k] = $v; $this->t['k'][$k] = $v; $this->priv[$k] = $v; $this->n[] = $v; $this->a[] = $v; return $this->a; }
    function all() { return [$this->a, $this->t, $this->priv, $this->n]; }
}

function main() {
    // copy on write
    $a = [1, 2, 3]; $b = $a; $a[1] = 'x'; $b[] = 4; show('cow', [$a, $b]);
    $a = ['k' => ['j' => 1], 'l' => 2]; $b = $a; $c = $a['k']; $a['k']['j'] = 5; $a['k'][] = 6; show('cow2', [$a, $b, $c]);
    $o = new P; $copy = $o->a; show('prop', $o->set(1, 'v')); show('prop2', $o->all()); show('prop3', $copy);
    $p = clone $o; $p->a[0] = 'clone'; show('clone', [$o->a, $p->a]);
    $a[1] = $a; $a['self'] = $a; show('self', $a);
    $o->a['o'] = $o->a; show('selfprop', $o->a);

    // results and chains
    $x = $a = []; $r = $a[] = $x[3] = 7; show('chain', [$a, $x, $r]);
    $v = 5; $a['v'] = $v; $v = 6; $a['w'] = $a['v'] = $v; show('chain2', $a);
    $a = [1, 2]; $a[$a[0]] = $a[1] = 9; show('chain3', $a);

    // keys that convert
    $a = [];
    foreach (['1', '01', '-1', '-0', 1.0, 2.7, true, false, null, '', 9223372036854775807] as $i => $k) { $a[$k] = $i; }
    var_dump($a);
    try { $a[] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $a['k'] = [PHP_INT_MAX => 1]; $a['k'][] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $a[[]] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $a[new stdClass] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }

    // references as variable, element, inner array
    $a = [1, 2, 'i' => [1]]; $r = &$a[1]; $a[1] = 'r'; $q = &$a; $q[0] = 'q'; $a[] = 'n'; $i = &$a['i']; $a['i'][0] = 'in'; $a['i'][] = 2;
    show('refs', [$a, $r, $q, $i]);
    $o = new P; $ra = &$o->a; $o->a[0] = 'viaref'; $rt = &$o->t; $o->t['k']['j'] = 2; $rt[] = 1; show('proprefs', [$o->a, $ra, $o->t]);
    $c = $a; $a[1] = 'both'; show('shared ref', [$a[1], $c[1], $r]);

    // other containers
    $u[2] = 1; $u['x']['y'][] = 2; show('undef', $u);
    $n = null; $n['a'] = 1; show('null', $n);
    $f = false; $f[1] = 1; show('false', $f);
    $s = 'abc'; $s[1] = 'XY'; $s[5] = '!'; show('string', $s);
    $o->s[0] = 'Z'; show('stringprop', $o->s);
    try { $k = 5; $k[1] = 2; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $a = ['i' => 5]; $a['i']['j'] = 2; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    $a = ['ao' => new ArrayObject([1])]; $a['ao'][0] = 'ao'; $a['ao']['z'] = 2; show('ao', $a);
    $a = ['m' => ['n' => null]]; $a['m']['n']['o'] = 1; $a['new']['er'] = 1; show('inner', $a);

    // properties that refuse
    try { $o->ro[0] = 2; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $o->ps[0] = 2; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $o->priv['x'] = 2; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { $o->hooked[0] = 2; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    $o->dyn = [1]; $o->dyn[0] = 'dyn'; show('dyn', $o->dyn);

    // statics
    P::$st[1] = 's'; P::$st[] = 't'; $k = P::$st; P::$st[0] = 'u'; show('static', [P::$st, $k]);
    P::$ts['a']['b'] = 2; P::$ts[] = 3; show('typed static', P::$ts);
    P::$ti = 5; P::$ti = null; P::$ti = '7'; var_dump(P::$ti);
    try { P::$ti = 'x'; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { P::$ts = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { P::$pst[0] = 1; } catch (Error $e) { echo $e->getMessage(), "\n"; }
    $sr = &P::$ti; $sr = 8; P::$ti = 9; try { $sr = 'x'; } catch (Error $e) { echo $e->getMessage(), "\n"; } var_dump($sr);
    try { P::$ti = 1.5; } catch (Error $e) { echo $e->getMessage(), "\n"; } var_dump(P::$ti);
}
main();

function dtors() {
    $a = [new D('a'), 'k' => [new D('b')], 3 => 1];
    $a[0] = 1; echo "after a\n";
    $a['k'][0] = 2; echo "after b\n";
    $a[0] = new D('c'); $a[3] = 2; $a[0] = [new D('d')]; echo "after c\n";
    $a[0] = null; echo "after d\n";
    $o = new P; $o->a[0] = new D('e'); $o->a[0] = $o; $o->a[0] = 1; echo "after e\n";
    P::$st = new D('f'); P::$st = 1; echo "after f\n";
    $o->s = new D('g'); $o->s = 'x'; echo "after g\n";
    $keep = new D('h'); $a[0] = $keep; $a[0] = 1; echo "h kept\n";
}
dtors(); echo "\n";

// a destructor that changes the array being written
class W { function __destruct() { global $g; $g['w'] = 'dtor'; $g[0] .= '+'; } }
$g = [new W]; $g[0] = 'new'; show('dtor writes', $g);

function loops() {
    $a = [1, 2, 3];
    foreach ($a as $k => $v) { $a[$k] = $v * 2; $a[] = $v; } show('by value', $a);
    $a = [1, 2, 3];
    foreach ($a as $k => &$v) { if (count($a) < 6) { $a[] = $v * 10; $a[0] = 'z'; } $v = "$v."; } unset($v); show('by ref', $a);
    $a = ['x' => [1, 2]];
    foreach ($a['x'] as &$v) { if (count($a['x']) < 5) $a['x'][] = $v + 1; } unset($v); show('inner by ref', $a);
    $o = new P;
    foreach ($o->a as $k => $v) { $o->a[$k + 1] = $v; } show('prop by value', $o->a);
}
loops();

function order() {
    $a = [0, 0, 0, 0]; $i = 0;
    $a[$i++] = $i++; $a[$i] = $i = 3; show('order', [$a, $i]);
    $f = function ($t, $v) { echo "$t "; return $v; };
    $a[$f('key', 1)] = $f('value', 2); $a['n'][$f('k1', 1)][$f('k2', 2)] = $f('v', 3); show('order2', $a);
    $g = function () use (&$a) { $a = ['replaced']; return 'v'; };
    $a[5] = $g(); show('value replaces', $a);
    $h = function () use (&$a) { $a = 'string'; return 0; };
    $a[$h()] = 'S'; show('key replaces', $a);
    $o = new P; $k = function () use ($o) { $o->a = ['x' => 1]; return 'y'; };
    $o->a[$k()] = 2; show('prop key replaces', $o->a);
    $o->a['z'] = $k(); show('prop value replaces', $o->a);
}
order();

set_error_handler(function ($no, $msg) { echo "[$msg] "; $GLOBALS['arr'] = ['handler' => 1]; return true; });
$arr = [1, 2]; $arr[$undef] = 1; show('undef key', $arr);
$arr = [1, 2]; $arr[1.5] = 'f'; show('float key', $arr);
$arr = ['a' => [1]]; $arr['a'][$undef] = 'n'; show('inner undef key', $arr);
$arr = [1, 2]; $arr['q'] .= 'x'; show('compound missing', $arr);
$arr = [1, 2]; $arr[1] = "$undef"; show('value warns', $arr);
restore_error_handler();

// compound and by name
$arr = ['n' => 1, 's' => 'a', 'i' => ['x' => 1]]; $arr['n'] += 2; $arr['s'] .= 'b'; $arr['i']['x'] *= 5; $arr['c'] ??= 'd'; $arr['n'] ??= 'no'; show('compound ok', $arr);
$name = 'arr'; $$name['by'] = 'name'; $GLOBALS['arr']['g'] = 1; $GLOBALS['fresh'] = [1]; $GLOBALS['fresh'][0] = 2; show('by name', [$arr, $fresh]);
$$name = 5; $GLOBALS['zz'] = 6; show('by name whole', [$arr, $zz]);

class TR { public array $a = [1]; public ?array $n = [1]; }
$t = new TR; $tr = &$t->a; $tr[0] = 2; $tr[] = 3; $t->a[] = 4; show('typed ref', $t->a);
try { $tr = 5; } catch (Error $e) { echo $e->getMessage(), "\n"; }
$t->n[0] = 'n'; $t->n = null; $t->n[] = 1; show('nullable', $t->n);
