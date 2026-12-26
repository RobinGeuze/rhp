<?php
// The arrays a trace is made of: each is the script's own to write to,
// whatever they share inside.
class T
{
    public function none() { return debug_backtrace(); }
    public static function some($a, $b = 2) { return debug_backtrace(); }
    public function rest(...$r) { return debug_backtrace(); }
    public function gen() { yield from $this->inner(); }
    private function inner() { yield (new Exception)->getTrace(); }
}
function thrown($x) { return (new Exception)->getTrace(); }
function none() { return debug_backtrace(); }
function shape(array $trace): void
{
    foreach ($trace as $f) {
        unset($f['file'], $f['object']);
        echo json_encode($f), "\n";
    }
}

shape((new T)->none());
shape((new T)->none(1, 2));
shape(T::some(1));
shape((new T)->rest());
shape((new T)->rest(1, k: 2));
shape(none());
shape(none(7));
foreach ((new T)->gen() as $t) {
    shape($t);
}
shape(array_map('thrown', [1])[0]);

// writing to one frame changes no other
$a = (new T)->none();
$b = (new T)->none();
$a[0]['args'][] = 'added';
$a[0]['type'][0] = '=';
$a[0]['new'] = 1;
unset($a[0]['line']);
$a[0]['args']['self'] = &$a[0]['args'];
shape($b);
shape((new T)->none());
echo implode(' ', array_keys($a[0])), ' ', $a[0]['type'], ' ', count($a[0]['args']), "\n";

// $a[] = on arrays whose next key is not their length
$p = [1, 2, 3];
unset($p[2]);
$p[] = 'x';
$q = [5 => 'a'];
$q[] = null;
$r = [];
for ($i = 0; $i < 9; $i++) {
    $r[] = $i;
}
array_pop($r);
$r[] = 'last';
echo json_encode([$p, $q, $r]), "\n";
$m = [PHP_INT_MAX => 1];
try {
    $m[] = 2;
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
