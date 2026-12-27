<?php
// ReflectionMethod's own argument count, by-reference constructor parameters,
// static variables known at compile time, functions of a closure with a scope.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class C { function __call($n, $a) { return [$n, $a]; } function m(&$r, $s = 1) { $r++; return $r; } function __destruct() { echo "d\n"; } }
$m = new ReflectionMethod('C', 'm');
foreach ([[], [new C, 1, 2, 3], [new C], [null]] as $args) {
    foreach (['invoke', 'invokeArgs'] as $f) {
        try { var_dump($m->$f(...$args)); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
    }
}
try { $m->invokeArgs(object: new C, args: [1], x: 2); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
try { var_dump($m->invokeArgs(args: ['r' => 5], object: new C)); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
try { var_dump($m->invoke(r: 5, object: new C)); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
class D { function __construct(&$a, &...$b) { $a = 2; $b[0] = 9; throw new Exception; } function __destruct() { echo "destroyed\n"; } }
$x = 1; $y = 1;
foreach ([[&$x, &$y, 3], [1], ['a' => 1]] as $a) {
    try { (new ReflectionClass('D'))->newInstanceArgs($a); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; }
    try { (new ReflectionClass('D'))->newInstance(...$a); } catch (Exception $e) { echo $e->getTraceAsString(), "\n"; }
}
var_dump($x, $y);
class S { const X = 1; private const Y = [self::X => 'q']; function f() { static $a = self::Y, $b = S::X + 1, $c = self::Z, $d = [PHP_INT_SIZE => PHP_VERSION_ID > 5], $e = static::class, $g = self::class; return [$a, $b, $c, $d]; } const Z = 7; }
var_dump((new ReflectionMethod('S', 'f'))->getStaticVariables(), (new S)->f());
$c = (function (self $x) { return $this; })->bindTo(new S, 'S');
$p = (new ReflectionFunction($c))->getParameters()[0];
$d = $p->getDeclaringFunction();
echo $d, $d->class, ' ', $d->name, "\n"; var_dump($d->isClosure(), $d->isPublic(), $d->getModifiers(), $p->getClass()->name, $d->isInternal());
$q = (new ReflectionFunction((new S)->f(...)));
var_dump($q->isClosure(), $q->isStatic());
class P1 { private $p; private static $s; protected $q; } #[AllowDynamicProperties] class P2 extends P1 {}
$o = new P2; $o->p = 1; $o->s = 2; $o->zz = 3; echo new ReflectionObject($o);
trait T { static final $x; } class U { use T; } echo new ReflectionProperty('U', 'x');
