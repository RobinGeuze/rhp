<?php
// Messages print an anonymous class's name whole, its NUL and place
// included; traces and types cut it.
$show = fn($s) => preg_replace('/(FILE:\d+\$)[0-9a-f]+/', '$1N', str_replace([__DIR__ . DIRECTORY_SEPARATOR, basename(__FILE__), "\0"], ['', 'FILE', '\0'], $s));
$o = new class { private $p; private const K = 1; private function m() {} public function r(): int { return 'x'; } public static function st(self $x) {} public int $t; };
foreach ([
    fn() => $o->p, fn() => $o::K, fn() => $o->m(), fn() => $o->none(), fn() => $o::none(), fn() => $o::NONE, fn() => $o::$none,
    fn() => $o->r(), fn() => $o->st(1), fn() => $o->t, fn() => $o->t = 'x', fn() => (string)$o, fn() => $o + 1, fn() => $o[0], fn() => $o(),
    fn() => clone(1), fn() => strlen($o), fn() => call_user_func([$o, 'none']), fn() => (new ReflectionClass('stdClass'))->newInstanceArgs([$o]),
    fn() => $o->dyn, fn() => $o->dyn2 = 1, fn() => (int)$o, fn() => throw new Exception(get_class($o)),
] as $f) {
    set_error_handler(function ($n, $m) use ($show) { echo $n, ' ', $show($m), "\n"; return true; });
    try { $f(); } catch (Throwable $e) { echo $e::class, ': ', $show($e->getMessage()), "\n"; }
}
function inner($x) { throw new Exception('t'); }
class_alias($o::class, 'Anon');
try { (new class { function go($o) { inner($o); } })->go($o); } catch (Exception $e) { echo $show($e->getTraceAsString()), "\n"; }
