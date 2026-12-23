<?php
// `$a[k] op= v` and `$a[k]++` on an element, below a property and below a
// static property: the plain case, and all that is not plain.
class Box implements ArrayAccess
{
    private $d = ['k' => 1];
    public function offsetGet($o): mixed { echo "get($o) "; return $this->d[$o] ?? null; }
    public function offsetSet($o, $v): void { echo "set($o) "; $this->d[$o] = $v; }
    public function offsetExists($o): bool { return true; }
    public function offsetUnset($o): void {}
}
class O
{
    public $a = [1, 'k' => 2, 'n' => ['m' => 3]];
    public array $t = [1, 2];
    public int $i = 5;
    public private(set) array $ps = [1];
    public array $hooked { get => $this->store; set { echo 'hook '; $this->store = $value; } }
    private array $store = [1];
    public static $s = 1;
    public static int $si = 1;
    public static ?int $un = null;
    public static int $uninit;
    public static array $sa = [1, 'k' => ['j' => 2]];
    public private(set) static int $sps = 1;
    public private(set) static array $spa = [1];
    public function __construct(public readonly array $ro = [1], public readonly Box $b = new Box) {}
    public static function inside() { self::$sps += 2; self::$sps++; self::$spa[0]++; self::$spa[0] += 5; echo self::$sps, ' ', self::$spa[0], "\n"; }
}
set_error_handler(function ($no, $m) { echo "<$m> "; return true; });
function show(...$v) { echo json_encode($v), "\n"; }
function attempt(callable $f) { try { show($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; } }

function run()
{
    // Plain, with the value of the expression.
    $a = [1, 'k' => 2, '7' => 3, 'n' => ['m' => [4]]]; $k = 'k'; $i = 7;
    show($a[0]++, ++$a[0], $a[$k]--, --$a[$k], $a['7']++, $a[$i]++, $a['n']['m'][0]++, --$a['n']['m'][0], $a);
    show($a[0] += 2, $a[$k] -= 1, $a[$i] *= 2, $a['n']['m'][0] <<= 3, $a['n']['m'][0] .= 'x', $a);
    // Shared arrays are separated, at every depth.
    $b = $a; $b[0]++; $b['n']['m'][0] = 1; $c = $b; $c['n']['m'][0]++; $c['n']['m'][0] += 5; $n = $c['n']; $n['m'][0]--; show($a, $b, $c, $n);
    // Missing and null.
    $a = [null, 'n' => null]; show($a[0]++, $a['x']++, $a['y'] += 1, $a['n']['z']++, $a['n']['w'] += 2, $a);
    $a = [1]; attempt(function () use ($a) { $a[] += 1; return $a; }); attempt(function () use ($a) { $a[]++; return $a; });
    $u[0]++; show($u); $u2['k'] += 1; show($u2);
    attempt(function () use ($a) { $a[$nokey]++; return $a; }); attempt(function () use ($a) { $a[$nokey] += 1; return $a; });
    attempt(function () use ($a) { $a[null] += 1; return $a; });
    attempt(function () use ($a) { $a[true]++; $a[false]++; return $a; }); attempt(function () use ($a) { $a[[]]++; return $a; });
    // Other types, overflow.
    $a = [PHP_INT_MAX, PHP_INT_MIN, 1.5, '5', 'az', null, 'x' => [1], 'b' => true];
    $a[0]++; $a[1]--; $a[2]++; $a[3]++; $a[4]++; $a[5]--; show($a); attempt(function () use ($a) { $a['x']++; }); attempt(function () use ($a) { return $a['b']++; });
    attempt(function () use ($a) { $a[2] .= 'z'; $a[4] += 1; }); attempt(function () use ($a) { $a['x'] += [3, 4]; return $a['x']; }); attempt(function () use ($a) { $a[3] /= 0; });
    // References: elements, variables, containers.
    $a = [1, 2]; $r = &$a[0]; $a[0]++; $a[0] += 10; show($a, $r); $copy = $a; $copy[0]++; show($a[0]); unset($r);
    $a = [1]; $r = &$a; $r[0]++; $r[0] += 3; show($a); unset($r);
    $a = ['n' => [1]]; $r = &$a['n']; $a['n'][0]++; $a['n'][0] += 1; show($r); unset($r);
    $o = new O; $a = [&$o->i]; $a[0]++; $a[0] += 1; show($o->i); attempt(function () use (&$a) { $a[0] .= 'x'; }); show($o->i);
    $o->i = PHP_INT_MAX; attempt(function () use (&$a) { $a[0]++; });
    // While a foreach by reference walks the array.
    $a = [1, 2, 3]; foreach ($a as $k2 => &$v) { $a[2]++; $a[$k2] += 10; if ($v > 12) { $a[] = 0; if (count($a) > 5) { break; } } } unset($v); show($a);
    // Strings and other containers.
    $s = 'abc'; attempt(function () use ($s) { $s[0]++; }); attempt(function () use ($s) { $s[0] .= 'x'; }); $n = 5; attempt(function () use ($n) { $n[0]++; return $n; });
    // Properties.
    $o = new O; $p = $o->a; show($o->a[0]++, ++$o->a['k'], $o->a['n']['m'] += 4, $o->a, $p); show($o->t[1]++, $o->t[0] -= 5, $o->t);
    attempt(function () use ($o) { $o->ro[0]++; }); attempt(function () use ($o) { $o->ro[0] += 1; }); attempt(function () use ($o) { $o->ps[0]++; }); attempt(function () use ($o) { $o->ps[0] += 1; });
    attempt(function () use ($o) { $o->hooked[0]++; }); attempt(function () use ($o) { $o->hooked[0] += 1; });
    $o->b['k']++; $o->b['k'] += 2; echo "\n"; $b = new Box; show($b['k']++, $b['k'] += 1);
    $o->dyn = [1]; $o->dyn[0]++; $o->dyn[0] += 1; show($o->dyn); unset($o->a); attempt(function () use ($o) { $o->a[0]++; return $o->a; });
    // Static properties.
    show(O::$s++, ++O::$s, O::$s += 2, O::$si--, O::$si .= '5', O::$sa[0]++, O::$sa['k']['j'] += 3, O::$sa);
    attempt(function () { O::$si .= 'x'; }); attempt(function () { O::$un++; return O::$un; }); attempt(function () { O::$un .= 'q'; });
    attempt(function () { O::$uninit++; }); attempt(function () { O::$uninit += 1; }); attempt(function () { O::$sps++; }); attempt(function () { O::$sps += 1; }); attempt(function () { O::$spa[0]++; }); attempt(function () { O::$spa[0] += 1; });
    O::$si = PHP_INT_MAX; attempt(function () { O::$si++; }); show(O::$si); O::inside();
    $r = &O::$s; O::$s++; O::$s += 1; show($r); unset($r);
    // By name, after a static property's write was given up.
    $name = 'dynamic'; $$name = 1; $$name++; $$name += 2; $$name = [$$name]; ${$name}[0]++; ${$name}[0] += 1; show($$name);
    $GLOBALS['g'] = 1; $GLOBALS['g']++; $GLOBALS['g'] += 2; $GLOBALS['g'] = [$GLOBALS['g']]; $GLOBALS['g'][0]++; $GLOBALS['g'][0] .= 'g'; show($GLOBALS['g']);
    try { O::$si += throw new Exception('given up'); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    try { O::$sa[(function () { throw new Exception('key'); })()]++; } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    $$name = 'text'; $$name .= '!'; $GLOBALS['g'] = 'text'; $GLOBALS['g'] .= '!'; show($$name, $GLOBALS['g']);
}
run();
// A handler that replaces the array while a key is reported missing.
set_error_handler(function ($no, $m) { echo "<$m> "; $GLOBALS['h'] = 'replaced'; return true; });
$h = [1]; $h['no']++; show($h); $h = [1]; $h['no'] += 1; show($h);
