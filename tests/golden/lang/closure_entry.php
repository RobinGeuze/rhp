<?php
// Calls of closures: captures come before the parameters, those by
// reference share the variable; scope, called class and $this are the
// closure's; errors, traces and defaults are those of any call.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
class Dt { function __construct(public $n) {} function __destruct() { echo "~$this->n "; } }
function shape(array $t) { return implode(' <- ', array_map(fn($f) => ($f['class'] ?? '') . ($f['type'] ?? '') . preg_replace('/:[^:}]*(:\d+})/', '$1', $f['function']) . '#' . count($f['args'] ?? []) . '@' . ($f['line'] ?? '-'), $t)); }
$a = 1; $b = [1]; $r = 0;
$f = function ($x, $y = 5, $z = PHP_INT_SIZE) use ($a, &$r, $b) { $a++; $b[] = $x; $r += $x; return "$a " . count($b) . " $r $x $y $z"; };
for ($i = 0; $i < 3; $i++) echo $f($i), ' | ', $f($i, 2, 3), "\n";
echo "$a ", count($b), " $r\n";
$swap = function () use (&$r, $a) { $r = [$a]; $t = &$r; $t[] = 2; return $r; };
echo json_encode($swap()), json_encode($r), "\n";
// Destruction: what goes with the call, and in which order.
function order() {
    $c = new Dt('capture');
    $g = function ($p, $q = null) use ($c) { $l = new Dt('local'); echo 'body '; };
    unset($c);
    $g(new Dt('arg'), new Dt('arg2')); echo "after\n";
    $g(new Dt('arg3')); echo "after\n";
    $h = $g; $g = null; $h(1); echo "again\n"; $h = null; echo "gone\n";
    (function ($x) use ($h) { echo 'temp '; })(new Dt('t1')); echo "after\n";
    (function () { return new Dt('unused'); })(); echo "after\n";
    $keep = (function () { return new Dt('used'); })(); echo "kept\n";
}
order(); echo "\n";
// It unsets or replaces the variable it is called through.
$self = function ($n) use (&$self) { $self = null; $d = new Dt('in'); return "still $n"; };
echo $self(1), "\n"; var_dump($self);
$self = function ($n) use (&$self) { $old = $self; $self = fn($m) => "new $m"; return $n . ($n < 2 ? ' ' . $self($n) : ''); };
echo $self(1), ' ', $self(2), "\n";
$fib = function ($n) use (&$fib) { return $n < 2 ? $n : $fib($n - 1) + $fib($n - 2); };
echo $fib(15), "\n";
// Static variables belong to the closure object.
$mk = function () { return function () { static $n = 0; return ++$n; }; };
$c1 = $mk(); $c2 = $mk(); echo $c1(), $c1(), $c2(), $c1(); $c3 = clone $c1; echo $c3(), $c1(), "\n";
// Scope, $this and called class.
class S { private $v = 's'; static function st() { return static fn() => static::class . self::class; } function get() { return function ($w) { return $this->v . $w . static::class; }; } }
class S2 extends S { private $v = 's2'; }
class T { private $v = 't'; }
foreach ([S::st(), S2::st(), S::st()] as $g) echo $g(), ' ';
$g = (new S2)->get();
foreach ([$g, $g->bindTo(new S), Closure::bind(function ($w) { return $this->v . $w . static::class; }, new T, T::class), $g] as $h) echo $h('-'), ' ';
echo "\n";
// Types, counts, traces.
$typed = function (int $i, ?S $s = null, string ...$rest): string { return $i + 1; };
$one = function (int $i): int { return $i; };
foreach ([[1], ['2'], ['x'], [], [1.5], [3, new S], [3, new T], [1, null, 'a', 2]] as $args) {
    foreach ([$typed, $one] as $k => $t) {
        try { var_dump(count($args) == 0 ? $t() : (count($args) == 1 ? $t($args[0]) : (count($args) == 2 ? $t($args[0], $args[1]) : $t(...$args)))); }
        catch (Throwable $e) { echo get_class($e), ': ', preg_replace(['/{closure:[^}]*}/', '/ in \S+ on/', '/called in \S+/'], ['{closure}', ' in F on', 'called in F'], $e->getMessage()), ' ', $e->getLine(), "\n"; }
    }
}
$tr = function ($x, $y) { return shape(debug_backtrace()) . ' args ' . json_encode(func_get_args()) . func_num_args(); };
echo $tr(1, 2), "\n", $tr(1, 2, 3), "\n";
function through($f) { return $f(1, 2); }
echo through($tr), "\n", implode("\n", array_map($tr, [1, 2], [3, 4])), "\n";
$ref = function (&$x, $y) { $x += $y; };
$v = 1; $ref($v, 2); $ref($v, 3); echo $v, "\n";
$rr = function &() use (&$v) { return $v; };
$w = &$rr(); $w = 100; echo $v, "\n";
$gen = function ($n) use ($a) { for ($i = 0; $i < $n; $i++) yield $a + $i; };
echo implode(',', iterator_to_array($gen(3))), "\n";
// Exceptions leave through it.
$ex = function ($d) use (&$ex) { $o = new Dt("d$d"); try { if ($d == 0) throw new Exception('deep'); $ex($d - 1); } finally { echo "f$d "; } };
try { $ex(2); } catch (Exception $e) { echo $e->getMessage(), ' ', shape($e->getTrace()), "\n"; }
unset($e);
echo "end\n";
