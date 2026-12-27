<?php
// A closure with a scope: the ReflectionMethod its parameters declare.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class A { static function s(self $x) {} function t() { return fn(self $y) => 1; } static $z = [1, 2]; const Q = NAN; const R = -0.0; }
class B extends A {}
foreach (['A', 'B'] as $c) {
    $r = new ReflectionFunction($c::s(...)); echo $r; $p = $r->getParameters()[0]; $d = $p->getDeclaringFunction(); echo get_class($d), ' ', $d->class ?? '-', "\n"; echo $p->getDeclaringClass()->name, ' ', $p->getClass()->name, "\n";
}
$r = new ReflectionFunction((new B)->t()); echo $r; $d = $r->getParameters()[0]->getDeclaringFunction(); echo get_class($d), $d->class, $d->name, "\n"; echo $d;
var_dump($d->hasPrototype(), $d->isConstructor(), $d->isFinal(), $d->isAbstract(), $d->getDeclaringClass()->name, $d->getClosureScopeClass()->name);
try { var_dump($d->invoke(new B, new A)); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
try { var_dump(get_class($d->getClosure(new B))); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
echo new ReflectionClass('A');
var_dump((new ReflectionMethod('A', 't'))->isClosure(), (new ReflectionMethod($r->getClosure(), '__invoke'))->isClosure());
class S2 { static function mk() { return static fn(self $x, $k = 2) => [$k, static::class]; } }
$d = (new ReflectionFunction(S2::mk()))->getParameters()[0]->getDeclaringFunction();
var_dump($d->isStatic(), $d->invoke(null, new S2), $d->invokeArgs(null, [new S2, 5]));
try { $d = $r->getParameters()[0]->getDeclaringFunction(); $d->invokeArgs(new S2, [1]); } catch (Throwable $e) { echo $e->getMessage(), "\n"; }
