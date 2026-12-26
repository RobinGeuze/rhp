<?php
// A name that BcMath\Number does not have: read with a warning, also for a
// write, and never made. (php writes through a reference to it into its own
// null, so none is written here.)
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
$n = new BcMath\Number('1.5');
$t = function ($f) {
    try {
        echo json_encode($f()), "\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
};
$t(fn() => $n->foo);
$t(function () use ($n) { $r = &$n->foo; return $r; });
$t(function () use ($n) { $n->foo .= 'x'; });
$t(function () use ($n) { $n->foo++; });
$t(fn() => ++$n->foo);
$t(fn() => $n->foo ??= 1);
$t(fn() => $n->foo ?? 'default');
$t(fn() => [isset($n->foo), empty($n->foo), isset($n->value), property_exists($n, 'foo')]);
$t(function () use ($n) { $n->foo->x = 1; });
$t(function () use ($n) { $n->foo = 1; });
$t(function () use ($n) { unset($n->foo); });
$t(function () use ($n) { unset($n->foo['a']); });
$t(function () use ($n) { foreach ($n->foo as &$x); });
$t(function () use ($n) { $n->value .= '1'; });
$t(fn() => [method_exists($n, '__get'), (new ReflectionClass($n))->hasMethod('__set')]);
var_dump($n);
