<?php
// Writes to static properties, and == and <=> of objects.
class D { function __construct(public $n) {} function __destruct() { echo "~$this->n "; } }
class S {
    public static $any = 1; public static int $int = 0; public static ?string $str = null; public static float $f = 0.0;
    public static array $list = []; public static self|null $me = null; private static $own = 'own'; public private(set) static int $ro = 1;
    static function set($v) { return self::$own = $v; }
    static function get() { return [self::$own, static::$ro = 5]; }
}
class T extends S { public static $any = 'T'; }
function t(callable $f) { try { echo json_encode($f()), "\n"; } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
t(function () { S::$any = 2; T::$any = 3; T::$int = 4; return [S::$any, T::$any, S::$int, S::set('x'), S::get()]; });
t(function () { S::$int = '12'; S::$f = 3; S::$str = 5; return [S::$int, S::$f, S::$str]; });
t(function () { S::$int = 'x'; });
t(function () { S::$list = 1; });
t(function () { S::$ro = 1; });
t(function () { S::$own = 1; });
t(function () { S::$none = 1; });
t(function () { S::$list[] = 'a'; S::$list['k'] = 'b'; S::$list[] = $x = 'c'; S::$list['1'] = 'd'; S::$list['n']['m'] = 1; return S::$list; });
t(function () { S::$any = [1]; $r = &S::$any; S::$any[] = 2; $r[] = 3; S::$any = 'over'; return $r; });
t(function () { $r = &S::$int; $r = 7; S::$int = 8; return $r; });
t(function () { S::$any = [new D('a'), new D('b')]; S::$any[0] = 'gone'; echo '| '; S::$any = new D('c'); echo '| '; return S::$any = null; });
t(function () { S::$any = 'str'; S::$any[] = 'x'; });
t(function () { S::$any = 'str'; S::$any[1] = 'x'; $c = 'T'; $c::$any = [5]; $c::$any[] = $c::$any; return [S::$any, T::$any]; });
t(function () { S::$me = new T; S::$me = null; return S::$me; });
spl_autoload_register(function ($c) { echo "load $c "; (function ($n) { $deep = function ($n) use (&$deep) { return $n ? $deep($n - 1) + 1 : 0; }; $deep(300); })(1); eval("class $c { static \$p = 1; static \$l = [1]; }"); });
t(function () { A1::$p = 5; A2::$l[] = 6; return [A1::$p, A2::$l, isset(A3::$p), isset(A4::$q), A5::$p]; });

class V { public $a; public $b; protected $c = 0; public ?V $next = null; public int $u; function __construct($a, $b, $c = 0) { $this->a = $a; $this->b = $b; $this->c = $c; } function un() { unset($this->b); return $this; } function __get($n) { echo "get $n "; } }
$vals = [new V(1, 'x'), new V(1, 'x'), new V(2, 'x'), new V('1', 'x'), new V(1, 'y'), new V(1, 'x', 1), new V(1.0, 'x'), new V(null, 'x'), new V(false, 'x'), new V(NAN, 'x'), new V([1], 'x'), (new V(1, 'x'))->un(), new V(1, '1e1'), new V(1, '10')];
$dyn = new stdClass; $dyn->a = 1; $dyn2 = new stdClass; $dyn2->a = 1;
foreach ($vals as $i => $x) { foreach ($vals as $y) echo $x == $y ? '=' : '.', $x <=> $y, $x < $y ? '<' : ' ', ' '; echo "\n"; }
var_dump($dyn == $dyn2, $dyn == new stdClass, new V(1, 1) == $dyn, new D(1) == new D(1), new ArrayObject([1]) == new ArrayObject([2]), new ArrayObject([1]) == new ArrayObject([1]));
$p = new V(1, 2); $q = new V(1, 2); $p->next = $q; $q->next = $p;
try { var_dump($p == $q); } catch (Error $e) { echo $e->getMessage(), "\n"; }
$p->a = 5;
try { var_dump($p == $q, $p <=> $q); } catch (Error $e) { echo $e->getMessage(), "\n"; }
$r = new ReflectionClass('V'); $l1 = $r->newLazyGhost(function ($o) { echo "init "; $o->__construct(1, 'x'); });
var_dump($l1 == new V(1, 'x'));
