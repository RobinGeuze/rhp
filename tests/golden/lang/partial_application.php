<?php
// Partial function application: what each kind of callee makes.
function show(Closure $f): void {
    $s = (string) new ReflectionFunction($f);
    echo preg_replace('~/\S*/~', '', $s);
}
function tr(Throwable $e): void {
    echo get_class($e), ': ', preg_replace('~/\S*/~', '', $e->getMessage()), "\n";
}
set_error_handler(function ($n, $m) { echo "$n: ", preg_replace('~/\S*/~', '', $m), "\n"; return true; });
function f(int $a, ?string $b = null, float ...$rest): array { return func_get_args(); }
function &r(array &$x, $k = PHP_INT_SIZE) { return $x; }
#[Deprecated("old")] function dep($a, $b) { return $a . $b; }
#[NoDiscard] function nd($a, $b) { return 1; }
function sens(#[SensitiveParameter] $secret, $b) { throw new Exception("s"); }
function gen($a, $b) { yield $a; yield $b; return 3; }

show(f(?));
show(f(1, ?));
show(f(?, 'x', ?, 1.5, ...));
show(f(b: 'x', a: ?));
show(f(...));
show(r(?, 3));
show(r(?, ...));
show(strlen(?));
show(str_replace('a', ?, ?));
show(array_multisort(?, ...));
var_dump(f(?, 'x', ?, 1.5, ...)(1, 2, 3, 4));
var_dump(f(b: ?, a: 5)('q'));

$arr = [1, 2];
$p = r(?, 3);
$z = &$p($arr);
$z[] = 3;
echo count($arr), "\n";

class A {
    public function __construct(private int $n = 1) {}
    public function m($a, $b) { return [$this->n, $a, $b, static::class]; }
    public static function s($a, $b) { return [static::class, $a, $b]; }
    private function priv($a) { return $a * 2; }
    public function pp() { return $this->priv(?); }
    public function __call($n, $a) { return [$n, $a]; }
    public static function __callStatic($n, $a) { return [$n, $a, static::class]; }
    public function __invoke(int $x, int $y) { return $x - $y; }
    public function self() { return self::s(?, 2); }
}
class B extends A {}
$b = new B(7);
show($b->m(?, 2));
show(B::s(1, ?));
echo json_encode([$b->m(?, 2)(1), B::s(1, ?)(2), $b->pp()(21), $b->nope(1, ?)(2), B::nope(?, x: 2)(1), $b(?, 1)(5), $b->self()(1)]), "\n";
echo implode(' ', array_map(intdiv(?, 2), [10, 20])), "\n";
echo 5 |> f(1, ?) |> count(...), "\n";

foreach ([
    fn() => f(?)(),
    fn() => f(?)('x'),
    fn() => f('x', ?),
    fn() => strlen(?)([]),
    fn() => strlen(?, ?),
    fn() => f(),
    fn() => f(c: ?),
    fn() => str_contains(?, needle: 1, foo: 2),
    fn() => undefined_function(?),
    fn() => (new A)->priv(?)(1),
    fn() => sens(?, 1)('hush'),
    fn() => $b(?, 'z'),
    fn() => compact(?),
    fn() => 'extract'(?),
    fn() => (new ReflectionFunction(f(?, 'a')))->getParameters()[0]->getDefaultValue(),
    fn() => serialize(f(?)),
    fn() => clone f(?),
] as $i => $t) {
    try { echo $i, ' '; $r = $t(); echo is_object($r) ? get_class($r) : json_encode($r), "\n"; } catch (Throwable $e) { tr($e); }
}
echo dep(?, 'b')('a'), "\n";
nd(?, 1)(1);
foreach (gen(?, 2)(1) as $v) { echo $v, "\n"; }
$f = f(?, 'x');
var_dump($f == f(?, 'x'), $f(1), (new ReflectionFunction($f))->getClosureUsedVariables());
var_dump((new ReflectionFunction(f(1, ?)))->isStatic(), (new ReflectionFunction($b->m(?, 1)))->getClosureThis() === $b);
const C = f(?, 'const');
echo json_encode((C)(4)), "\n";
function dflt($c = strtoupper(?)) { return $c('dflt'); }
echo dflt(), "\n";
