<?php
// Frames entered from a remembered call site: arguments, defaults, `$this`,
// what the function can see of its own call, and frames left by exceptions.
class D {
    public function __construct(public string $n) {}
    public function __destruct() { echo "~{$this->n} "; noise(3); }
    public function self() { return $this; }
    public function name() { return $this->n; }
    public function keep(D $other) { $mine = new D("{$this->n}.local"); return $other; }
    public function drop(D $other) { $tmp = [$other, $this]; }
    public static function make($n) { return new static($n); }
    public function fail(D $d, int $depth) {
        $l = new D("{$this->n}.$depth");
        if ($depth) { return $this->fail($d, $depth - 1); }
        throw new Exception("from {$l->name()}");
    }
}
function noise($n) { $a = $b = $c = $d = "x$n"; return $n ? noise($n - 1) : $a . $b . $c . $d; }
function defaults($a, $b = [1, 'two'], ?int $c = null, $d = PHP_INT_SIZE * 2, $e = 'e') {
    $b[] = 'mine';
    return count($b) . json_encode([$a, $b, $c, $d, $e]) . func_num_args() . json_encode(func_get_args());
}
function vars($p, $q = 5) { $r = $p; $name = 'dyn'; $$name = $q; extract(['p' => 'new', 'z' => 1]); return get_defined_vars(); }
function byval($a) { $a[] = 1; return $a; }
function trace($x) { return debug_backtrace()[0]['args'] + ['f' => debug_backtrace()[1]['function'] ?? null]; }
function undef($x) { unset($x); return @$x; }
function finals($x) { try { return $x; } finally { noise(1); } }
function loops(array $x) { foreach ($x as $k => &$v) { if ($k) { return $v; } } return null; }
function statics() { static $n = 0; return ++$n; }

for ($i = 0; $i < 3; $i++) {
    echo "round $i\n";
    echo defaults($i), "\n", defaults($i, [$i], $i, 'd'), "\n", defaults(1, 2 > 1 ? [] : 0, e: 'named'), "\n";
    try { echo defaults(), "\n"; } catch (ArgumentCountError $e) { echo preg_replace('/ in .* on line \d+/', '', $e->getMessage()), "\n"; }
    echo json_encode(vars($i)), json_encode(vars($i, 'q')), "\n";
    $arr = [$i]; $ref = &$arr;
    echo json_encode(byval($arr)), json_encode($arr), json_encode(byval($ref)), json_encode($ref), "\n";
    unset($ref);
    echo json_encode(trace($arr)), json_encode(trace($nothing ?? 'n')), "\n";
    var_dump(undef(4), finals($i), loops([1, 2, 3]), statics());
    $d = new D("d$i");
    echo $d->self()->self()->name(), ' ', (new D('temp'))->name(), ' ', D::make('made')->self()->name(), "\n";
    $d->keep(new D('arg'));
    echo "| ";
    $d->drop(new D('arg2'));
    echo "| ";
    $k = $d->keep(D::make('kept'));
    echo "| ", $k->name(), "\n";
    $k = null;
    echo "\n";
    try {
        $d->fail(new D('in-args'), 3);
    } catch (Exception $e) {
        echo "caught ", $e->getMessage(), ' ', count($e->getTrace()), "\n";
    }
    unset($e);
    echo "\n";
    $fiber = new Fiber(function (D $d) { $x = noise(200); $y = $d->keep(new D(Fiber::suspend(strlen($x)))); return $y; });
    echo $fiber->start($d), ' ';
    noise(400);
    $fiber->resume('sent');
    echo $fiber->getReturn()->name(), "\n";
    unset($fiber);
    $left = new Fiber(function (D $d) { $l = new D('left'); noise(300); $d->keep(D::make(Fiber::suspend())); });
    $left->start($d);
    unset($left);
    echo "\n";
}
echo "end\n";
