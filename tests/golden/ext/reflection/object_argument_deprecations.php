<?php
// Objects invoke(), setValue() and setRawValue() do not need or expect, and
// the texts around them.
set_error_handler(function ($no, $msg) { echo "[$no] $msg\n"; if (str_contains($msg, 'throw')) { throw new Exception('from handler'); } return true; });
class P { public $p = 1; public static function s() { return static::class; } public static function throwing() { echo "not called\n"; } public function i() { return 'i'; } }
class Q extends P { public static $zz = 1; const T = true; const F = false; private static $hidden = 1; }
class U { public function __construct() {} }
$m = new ReflectionMethod('Q', 's');
var_dump($m->invoke(null), $m->invoke(new P), $m->invokeArgs(new U, []));
try { (new ReflectionMethod('P', 'throwing'))->invoke(new P); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
$p = new ReflectionProperty('Q', 'p');
$objs = [new Q, new P, $u = new U];
foreach ($objs as $o) { $p->setValue($o, 5); $p->setRawValue($o, 6); echo get_class($o), ' ', $o->p, "\n"; }
$p = new ReflectionProperty('P', 'p');
$p->setValue(new Q, 5);
try { (new ReflectionProperty('Q', 'zz'))->setRawValue(new P, 1); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
$tries = [
    fn() => (new ReflectionProperty('Q', 'p'))->getRawValue(new P),
    fn() => (new ReflectionMethod('U', '__construct'))->getPrototype(),
    fn() => (new ReflectionClass('Q'))->setStaticPropertyValue('nope', 1),
    fn() => (new ReflectionProperty('Q', 'zz'))->skipLazyInitialization(new Q),
    fn() => (new ReflectionProperty('Q', 'zz'))->setRawValueWithoutLazyInitialization(new Q, 1),
    fn() => (new ReflectionProperty($u, 'p'))->skipLazyInitialization($u),
    fn() => (new ReflectionProperty('ReflectionClass', 'name'))->skipLazyInitialization(new ReflectionClass('P')),
    fn() => (new ReflectionProperty('Q', 'p'))->skipLazyInitialization(new P),
];
foreach ($tries as $f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
abstract class Ab { abstract public static function make(); }
foreach (['getClosure', 'invoke'] as $f) { try { (new ReflectionMethod('Ab', 'make'))->$f(null); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; } }
// Another closure.
$c = fn($x) => $x; $d = fn($x) => -$x;
$inv = new ReflectionMethod($c, '__invoke');
var_dump($inv->invoke(clone $c, 1), $inv->invoke($c->bindTo($u, null), 2));
foreach ([$d, strlen(...), $u] as $o) { try { $inv->invoke($o, 1); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; } }
$inv = new ReflectionMethod($m->getClosure(), '__invoke');
var_dump($inv->invoke(P::s(...)));
try { $inv->invoke((new P)->i(...)); } catch (ReflectionException $e) { echo $e->getMessage(), "\n"; }
// Booleans, static variables, namespaced names.
echo new ReflectionClassConstant('Q', 'T'), new ReflectionClassConstant('Q', 'F'), new ReflectionConstant('PHP_ZTS'), new ReflectionConstant('ZEND_THREAD_SAFE');
define('A\B\K', false);
#[A\Attr, Plain] function f() {}
$k = new ReflectionConstant('A\B\K');
echo $k; var_dump($k->inNamespace(), (new ReflectionConstant('E_ALL'))->inNamespace());
foreach ((new ReflectionFunction('f'))->getAttributes() as $a) { var_dump($a->inNamespace(), $a->getNamespaceName(), $a->getShortName()); }
$bound = 1;
echo preg_replace(['/@@ .*/', '/closure:.*:/'], ['@@', 'closure:F:'], new ReflectionFunction(function () use ($bound) { static $n = 0, $z; })), preg_replace(['/@@ .*/', '/closure:.*:/'], ['@@', 'closure:F:'], new ReflectionFunction(function () { static $n = 0; }));
