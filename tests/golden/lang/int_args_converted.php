<?php
// An int for a float or string parameter or return value, in many forms.
function trace(Throwable $e)
{
    foreach ($e->getTrace() as $f) {
        echo '  ', $f['function'], ' ';
        var_dump($f['args'] ?? null);
    }
}
function fl(float $x, $y = 1) { var_dump($x, func_get_args()); return $x; }
function nf(?float $x) { var_dump($x); }
function st(string $x) { var_dump($x); }
function su(string|bool $x) { var_dump($x); }
function fs(float|string $x) { var_dump($x); }
function fb(float|bool $x) { var_dump($x); }
function ifl(int|float $x) { var_dump($x); }
function ist(int|string $x) { var_dump($x); }
function fa(false|string $x) { var_dump($x); }
function cs(callable|string $x) { var_dump($x); }
function two(float $a, string $b, array $c) { var_dump($a, $b); }
function rf($x): float { return $x; }
function rs($x): string { return $x; }
function rnf($x): ?float { return $x; }
function rsf($x): string|float { return $x; }
function rb($x): bool { return $x; }
function rfin($x): float { try { return $x; } finally { echo 'finally '; } }
class O
{
    public float $p = 0.0;
    public function __construct(float $p, string $s = 'd') { $this->p = $p; var_dump($p, $s); }
    public function m(float $x): string { return 7; }
    public static function s(string $x): float { return 7; }
    public function __get($n): float { return 3; }
}
for ($i = 0; $i < 2; $i++) {
    fl(5);
    fl(PHP_INT_MAX, 2);
    nf(-3);
    st(12);
    st(-0);
    su(4);
    fs(9);
    fb(9);
    ifl(9);
    ist(9);
    fa(9);
    cs(9);
    var_dump(rf(1), rs(PHP_INT_MIN), rnf(2), rsf(3), rb(4), rfin(5));
    $o = new O(3, 4);
    var_dump($o->m(5), O::s(6), $o->nope);
    $f = fn(float $a, string $b): float => 8;
    var_dump($f(1, 2));
    var_dump(array_map(fn(float $a): string => 9, [1]));
    var_dump(array_map(function (string $a) { return $a; }, [1]));
    $v = 6;
    $r = &$v;
    fl($r);
    var_dump($v);
    try { two(1, 2, 3); } catch (TypeError $e) { echo preg_replace('~, called in.*~', '', $e->getMessage()), "\n"; trace($e); }
    try { fl(); } catch (ArgumentCountError $e) { echo get_class($e), "\n"; trace($e); }
    try { rf('x'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
}
echo "strict\n";
eval('declare(strict_types=1);
function sf(float $x): float { var_dump($x); return 1; }
function ss($x): string { return $x; }
for ($i = 0; $i < 2; $i++) {
    var_dump(sf(5));
    fl(6);
    foreach ([fn() => st(1), fn() => su(1), fn() => fa(1), fn() => ss(1), fn() => (new O(1))->m("1"), fn() => new O(1, 2)] as $f) {
        try { $f(); } catch (TypeError $e) { echo preg_replace("~, called in.*~", "", $e->getMessage()), "\n"; }
    }
    var_dump(array_map(function (string $a) { return $a; }, [1]));
}');
