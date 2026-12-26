<?php
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
// A property hook is in no function table, but its ReflectionMethod works.
abstract class P0 { abstract public int $h { get; } private $p { get => 1; } }
class P1 extends P0 { public int $h { get => 3; } public $p { get => 2; set => 1; } }
class P2 extends P1 {}
interface I { public int $h { get; } }
class HH implements I { public int $h { get => 1; set(int $v) { } } function m($a) {} }
class HK extends HH { public int $h { get => 2; } }
$t = function ($f) { try { $r = $f(); echo is_object($r) ? get_class($r) . ' ' . ($r->class ?? '') . ' ' . $r->name : var_export($r, true), "\n"; } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } };
$r = new ReflectionClass('HK');
$t(fn() => $r->hasMethod('$h::get')); $t(fn() => $r->getMethod('$h::get')); $t(fn() => new ReflectionMethod('HH', '$h::get'));
$t(fn() => ReflectionMethod::createFromMethodName('HH::$h::get')); $t(fn() => new ReflectionParameter(['HH', '$h::set'], 0)); $t(fn() => new ReflectionMethod('HH', '')); $t(fn() => $r->hasMethod('$')); $t(fn() => $r->getMethod(''));
foreach (['HH' => 'h', 'HK' => 'h', 'P1' => 'h', 'P2' => 'h', 'P2 ' => 'p'] as $c => $n) foreach ((new ReflectionProperty($c = trim($c), $n))->getHooks() as $h) {
    echo $h; $t(fn() => $h->getPrototype()); $t(fn() => $h->hasPrototype()); $t(fn() => $h->invoke(new $c, 3)); $t(fn() => get_class($h->getClosure(new $c)));
    foreach ($h->getParameters() as $p) { echo $p, "\n"; $t(fn() => $p->getDeclaringFunction()); $t(fn() => $p->getDeclaringClass()->name); }
}
foreach ([-1, -5, 0, 1, PHP_INT_MIN] as $i) foreach (['strlen', ['HH', 'm'], fn($q) => 1, ['HH', 'nope']] as $f) $t(fn() => new ReflectionParameter($f, $i));
