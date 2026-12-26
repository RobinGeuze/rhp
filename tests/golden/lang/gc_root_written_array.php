<?php
// An array in the root buffer that is written to stays the one root it is.
function by_ref(array &$c) { $c['e'] = 1; }
function two(array &$c) { $c['e'] = 1; $c[] = 2; array_pop($c); }
class C {
    public $p = ['e' => 1, 'f' => [1, 2]];
    function m() { $q = $this->p; unset($q); $this->p['e'] = 1; $this->p['f'][0]++; }
}
function roots(callable $f) {
    gc_collect_cycles();
    $f();
    $before = gc_status()['roots'];
    for ($i = 0; $i < 25000; $i++) {
        $f();
    }
    $s = gc_status();
    echo $s['roots'] - $before, ' ', $s['runs'], "\n";
}
$c = ['e' => 1];
$o = new C;
roots(function () use (&$c) { by_ref($c); });
roots(function () use (&$c) { two($c); });
roots(function () use ($o) { $o->m(); });
$c['self'] = &$c;
by_ref($c);
unset($c);
var_dump(gc_collect_cycles());

// Single characters are shared.
function used(callable $f) {
    $m = memory_get_usage();
    $x = $f();
    return memory_get_usage() - $m < 20000 + 16 * 8192 ? 'shared' : 'copies';
}
$s = str_repeat('0,', 4096);
echo used(function () use ($s) { $a = []; for ($i = 0; $i < 8192; $i++) { $a[] = $s[$i]; } return $a; }), "\n";
echo used(function () use ($s) { $a = []; for ($i = 0; $i < 8192; $i++) { $a[] = substr($s, $i, 1); } return $a; }), "\n";
echo used(fn() => explode(',', $s)), "\n";
echo used(fn() => preg_split('//', $s, -1, PREG_SPLIT_NO_EMPTY)), "\n";
$x = $s[0];
$y = $s[0];
$x[0] = 'z';
$y .= 'y';
var_dump($x, $y, $s[0], chr(48));
debug_zval_dump($s[0]);
