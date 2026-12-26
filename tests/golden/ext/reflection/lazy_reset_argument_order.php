<?php
// The object is checked before the callable.
$tries = [['stdClass', 1, 2], ['ArrayObject', new stdClass, 'nofunc'], ['stdClass', new stdClass, 'nofunc'], ['stdClass', new stdClass, null]];
foreach (['resetAsLazyGhost', 'resetAsLazyProxy'] as $m) {
    foreach ($tries as [$c, $o, $f]) {
        try { (new ReflectionClass($c))->$m($o, $f); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
    }
    echo (new ReflectionMethod('ReflectionClass', $m))->getParameters()[1], "\n";
}
class A { public $x; private function init($o) { $o->x = 5; } function go() { (new ReflectionClass($this))->resetAsLazyGhost($this, [$this, 'init']); var_dump($this->x); } }
(new A)->go();
