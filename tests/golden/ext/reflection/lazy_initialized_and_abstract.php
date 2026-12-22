<?php
class C { public int $a = 1; public readonly int $b; public public(set) readonly int $c; protected $d; }
$rc = new ReflectionClass('C');
$rp = new ReflectionProperty('C', 'a');
foreach (['newLazyGhost', 'newLazyProxy'] as $m) {
    $o = $rc->$m(function ($o) use ($m) { echo "init\n"; return $m === 'newLazyProxy' ? new C : null; });
    var_dump($rp->isInitialized($o), $rp->isInitialized($o));
    var_dump((new ReflectionProperty('C', 'b'))->isInitialized($o));
}
foreach ($rc->getProperties() as $p) {
    echo $p->getName(), ' ', $p->getModifiers(), ' ', implode(' ', Reflection::getModifierNames($p->getModifiers())), "\n";
}
abstract class Ab { private function __construct() {} abstract function m(); abstract static function s(); function __destruct() { echo "dtor\n"; } }
class Co extends Ab { function m() { return 'm'; } static function s() {} }
$try = function (callable $f) { try { var_dump($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; } };
$try(fn() => (new ReflectionMethod('Ab', 'm'))->getClosure((new ReflectionClass('Co'))->newInstanceWithoutConstructor())());
$try(fn() => (new ReflectionMethod('Ab', 's'))->getClosure());
$try(fn() => (new ReflectionClass('Ab'))->newInstance());
$try(fn() => (new ReflectionClass('Ab'))->newInstanceArgs([]));
$try(fn() => (new ReflectionClass('Co'))->newInstance());
