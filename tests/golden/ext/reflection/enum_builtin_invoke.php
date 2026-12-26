<?php
// invoke() and invokeArgs() of the methods an enum has from the engine.
enum E: string { case A = 'a'; case B = 'b'; const X = 1; static function f() { return static::class; } }
enum U { case One; }
$t = function ($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } };
foreach (['cases', 'from', 'tryFrom', 'FROM', 'f'] as $m) {
    $r = new ReflectionMethod('E', $m);
    echo $r->name, "\n";
    foreach ([[], ['a'], ['zz'], ['a', 'b'], [[]], [1], ['value' => 'b'], ['nope' => 1]] as $a) {
        $t(fn() => $r->invokeArgs(null, $a));
        $t(fn() => $r->invoke(null, ...$a));
    }
}
$t(fn() => (new ReflectionMethod('U', 'cases'))->invoke(null));
error_reporting(E_ALL & ~E_DEPRECATED);
$t(fn() => (new ReflectionEnum('E'))->getMethod('from')->invoke(E::A, 'b'));
$t(fn() => (new ReflectionMethod('BackedEnum', 'from'))->invoke(null, 'b'));
