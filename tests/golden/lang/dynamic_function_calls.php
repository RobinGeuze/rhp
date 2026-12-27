<?php
// $f(...) of a user function, by its name and as a first-class callable:
// arguments, results and releases are those of a plain call.
class D
{
    public function __construct(private string $n) {}
    public function __destruct() { echo "~{$this->n} "; }
}
function typed(int $a, float $b = 1.5, ?string $c = null): string { return var_export([$a, $b, $c], true); }
function by_ref(array &$a, $v) { $a[] = $v; return count($a); }
function rest($a, ...$r) { return $a . json_encode($r); }
function gen($n) { while ($n) { yield $n--; } }
function &ref_result() { static $s = 1; return $s; }
function make($n) { return new D($n); }
function keep($o) { echo 'in '; return 1; }
function where() { return (new Exception)->getTrace(); }
function nested($f, $n) { return $n ? $f($f, $n - 1) + 1 : 0; }
function uses_globals() { return count($GLOBALS['argv'] ?? []) > 0; }

foreach (['typed', 'TYPED', '\typed', typed(...)] as $f) {
    echo strtr($f(1), "\n", ' '), strtr($f('2', 3, 'x'), "\n", ' '), "\n";
    foreach ([[], ['no'], [1, 2, 3, 4], [1, 'c' => 4]] as $args) {
        try {
            echo strtr($f(...$args), "\n", ' '), "\n";
        } catch (Error $e) {
            echo get_class($e), ': ', preg_replace('/ in .* on line/', ' in FILE on line', $e->getMessage()), "\n";
        }
    }
    try {
        $f();
    } catch (Error $e) {
        echo preg_replace('/ in .* on line/', ' in FILE on line', $e->getMessage()), ' at ', $e->getLine(), "\n";
    }
}
foreach (['by_ref', by_ref(...)] as $f) {
    $list = [1];
    echo $f($list, 2), $f($list, 3), json_encode($list), "\n";
}
$f = 'rest';
echo $f(1), $f(1, 2, 3), "\n";
$f = 'gen';
foreach ($f(3) as $v) {
    echo $v;
}
$f = 'ref_result';
$r = &$f();
$r++;
echo ' ', $f(), "\n";

// a result nobody uses, and temporaries among the arguments
foreach (['make', make(...)] as $f) {
    $f('dropped');
    echo '| ';
    $o = $f('kept');
    echo '| ';
    unset($o);
    echo "\n";
}
foreach (['keep', keep(...)] as $f) {
    $f(new D('arg'));
    echo '| ', $f(new D('arg2')), "\n";
}
foreach (['where', where(...)] as $f) {
    $t = $f(1, 'x')[0];
    unset($t['file']);
    echo json_encode($t), "\n";
}
$f = 'nested';
echo $f($f, 200), ' ', ('uses_' . 'globals')() ? 'yes' : 'no', "\n";
$u = 5;
$name = 'typed';
$ref = &$name;
echo strtr($ref($u), "\n", ' '), "\n";
try {
    $f = 'no_such_function';
    $f(print 'never');
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
