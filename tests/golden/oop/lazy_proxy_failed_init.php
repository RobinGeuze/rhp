<?php
// A failed initializer's changes to the object are undone, for a proxy too.
#[AllowDynamicProperties]
class C { public int $a = 1; public int $b; public $c = 0; public static $s; public int $v { get => 3; } }
$r = new ReflectionClass('C');
foreach (['newLazyGhost', 'newLazyProxy'] as $make) {
    foreach ([fn() => throw new Exception('failed'), fn() => 1] as $end) {
        $o = $r->$make(function ($o) use ($end) { $o->a = 3; $o->b = 4; $o->d = 5; unset($o->c); return $end(); });
        $r->getProperty('c')->setRawValueWithoutLazyInitialization($o, 'raw');
        try { var_dump($o->a); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; }
        var_dump($o, $r->isUninitializedLazyObject($o));
    }
}
foreach (['s', 'v'] as $p) {
    foreach ([fn($p) => $p->skipLazyInitialization($o), fn($p) => $p->setRawValueWithoutLazyInitialization($o, 1)] as $f) {
        try { $f($r->getProperty($p)); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; }
    }
}
