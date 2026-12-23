<?php ob_start(fn($s) => preg_replace('/\\x00[^$]*\$[0-9a-f]+/', '\\\\0PLACE', $s)); // an anonymous class's place is the checkout's
// `$a[k] = $u`: when the undefined value is reported against the key's
// diagnostics, the old value's destructor and the element itself.
class D { function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; } }
set_error_handler(function ($n, $m) { echo "$m\n"; return true; });
(function () {
    $a = ['k' => new D(1)]; $a['k'] = $u; echo "x\n";
    $a = ['k' => ['j' => new D(2)]]; $a['k']['j'] = $u; echo "y\n";
    $x = [1 => [2 => 1]]; $x[1.5][2.5] = $u; $x[1.5][] = $u; $x[''] = 1; $x[null] = $u; var_dump($x);
    $s = new ArrayObject(['a' => ['b' => 1]]); $s['a']['b'] = $u; $s['z'] = $u;
    foreach (['abc', ''] as $c) {
        foreach (['k', '1x', null, 1.5, -9, []] as $k) {
            $a = $c;
            try { $a[$k] = $u; } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
            var_dump($a);
        }
    }
    $r = new class { public function __construct(public readonly array $ro = [1]) {} function f() { $this->ro[0] = $u; } };
    try { $r->f(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
})();
echo "-- the handler sees the old element, its exception comes after the write\n";
set_error_handler(function ($n, $m) { global $b; echo $m, ' ', json_encode($b), "\n"; throw new Exception('thrown'); });
foreach ([fn() => $GLOBALS['b']['k'] = $u, fn() => $GLOBALS['b'][] = $u] as $f) {
    $b = ['k' => 1];
    try { $f(); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
    echo json_encode($b), "\n";
}
set_error_handler(function ($n, $m) { global $str; echo $m, "\n"; $str = null; });
$str = str_repeat('ab', 2); $str[1] = $u; var_dump($str);
