<?php
// Callbacks that builtins run in a loop: what one does to the variable, the
// array or the closure it came from does not change the calls that follow.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
class Dt { function __construct(public $n) {} function __destruct() { echo "~$this->n "; } }
function f1($x) { return $x * 2; }
class M { private $k = 3; function m($x) { return $x * $this->k; } static function s($x) { return static::class . $x; } function run() { return array_map([$this, 'p'], [1, 2]); } private function p($x) { return $x + $this->k; } function __invoke($x) { return "i$x"; } function __call($n, $a) { return "$n($a[0])"; } static function __callStatic($n, $a) { return "s$n($a[0])"; } }
class N extends M {}
$cb = function ($x) use (&$cb) { $cb = null; return $x + 1; };
echo implode(',', array_map($cb, [1, 2, 3])), ' '; var_dump($cb);
$cb = function ($a, $b) use (&$cb, &$arr) { $cb = 'strcmp'; $arr = []; return $a <=> $b; };
$arr = [3, 1, 2]; usort($arr, $cb); echo json_encode($arr), "\n";
$o = new M; $pair = [$o, 'm'];
$chg = function ($x) use (&$pair) { $pair = null; return $x; };
echo implode(',', array_map($pair, [1, 2, 3])), "\n";
foreach (['f1', 'M::s', 'N::s', ['N', 's'], [$o, 'm'], [$o, 'nope'], ['M', 'nope'], $o, new N, 'strtoupper', f1(...), $o->m(...), N::s(...), strrev(...), $o->magic(...)] as $c) {
    echo implode(',', array_map($c, ['1', '2', '3'])), ' ', call_user_func($c, '4'), ' ', call_user_func_array($c, ['5']), "\n";
}
echo implode(',', $o->run()), "\n";
// By-reference parameters, defaults, more and fewer arguments, types.
$l = ['a' => 1, 'b' => 2]; array_walk($l, function (&$v, $k, $p = 'd') { $v = "$k$v$p"; }); echo json_encode($l), "\n";
array_walk($l, function ($v, $k, $p) { echo "$v-$k-$p "; }, 'user'); echo "\n";
foreach ([fn(int $x) => $x, fn(string $x): int => $x, function ($x, $y) {}, function () { return func_get_args(); }, fn(?M $x) => 1] as $i => $c) {
    try { echo json_encode(array_map($c, ['7', 'q'])), "\n"; } catch (Throwable $e) { echo get_class($e), ' ', preg_replace(['/{closure:[^}]*}/', '/ in \S+ on/'], ['{closure}', ' in F on'], $e->getMessage()), ' ', count($e->getTrace()), ' ', $e->getTrace()[1]['function'] ?? '-', ' ', isset($e->getTrace()[0]['line']) ? 'line' : 'internal', "\n"; }
}
// Nested loops of callbacks, and one that throws half-way.
echo json_encode(array_map(fn($r) => array_map(fn($c) => $c * count($r), $r), [[1, 2], [3], []])), "\n";
try { array_map(function ($x) { $d = new Dt($x); if ($x == 3) throw new Exception("at $x"); echo "ok$x "; return $d; }, [1, 2, 3, 4]); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
unset($e);
// The arguments, the result and the closure go when php lets them go.
echo implode('', array_map(function ($x) { static $n = 0; $n++; return $n . $x->n . ' '; }, [new Dt('a'), new Dt('b')])), "\n";
array_filter([1, 2], function ($x) { return new Dt("r$x"); }); echo "\n";
echo preg_replace_callback('/\d/', function ($m) { $d = new Dt($m[0]); return $m[0] + 1; }, 'a1b2c3'), "\n";
echo preg_replace_callback_array(['/a/' => fn($m) => 'b', '/b/' => function ($m) { return strtoupper($m[0]); }], 'abc'), "\n";
$big = range(1, 3); usort($big, fn($a, $b) => $b <=> $a); echo json_encode($big), "\n";
$w = [5, 3, 9]; uasort($w, static function ($a, $b): int { return $a - $b; }); echo json_encode($w), "\n";
$gen = array_map(function ($x) { yield $x; yield $x + 1; }, [1, 5]); foreach ($gen as $g) echo implode(',', iterator_to_array($g)), ' '; echo "\n";
echo array_reduce([1, 2, 3], function ($c, $i) { return $c . debug_backtrace()[1]['function'] . $i . ' '; }), "\n";
register_shutdown_function(function () { echo implode(',', array_map(fn($x) => $x, [1, 2])), "\n"; });
