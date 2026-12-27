<?php
// Refused placeholders in assert(), self and static without a class, and a late function's named argument.
foreach (['$a?->b?->c(...)', 'new A(?)', '$a?->m(?, x: ?)', 'new A(...)', 'new A(1, ...)', '$a?->m(...$b)'] as $e) {
    try { eval("assert(0 && ($e));"); } catch (Throwable $t) { echo get_class($t), ': ', $t->getMessage(), "\n"; }
}
foreach (['self::m(?)', 'static::m(...)', 'parent::m(?)', 'self::m(...)', '(function () { self::m(?); })()'] as $e) {
    try { eval("$e;"); } catch (Error $x) { echo $e, ': ', $x->getMessage(), "\n"; }
}
class A { static function m(...$a) { return static::class; } function t() { return (fn() => [self::m(?), static::m(...)])(); } }
class B extends A {}
echo (new B)->t()[0](1), (new B)->t()[1](), "\n";
echo Closure::bind(eval('return function () { return self::m(...)() . static::m(?)(1); };'), null, B::class)(), "\n";
set_error_handler(function ($n, $m) { echo "  $n: $m\n"; });
eval('late(a: $undef); late(1, b: $undef2); late(...[], r: $made); var_dump($made, isset($undef), isset($undef2)); function late($a = 1, $b = 2, &$r = 0) { $r = 5; }');
if (true) { function late2($a, &$b = null) { $b = 7; } }
late2(a: $u3, b: $u4); var_dump($u4, array_key_exists('u3', get_defined_vars()));
