<?php
// A by-value foreach's array stays a possible root over a collection, and
// a fiber's bound callable is collected with the fiber.
class T { public $self; function __construct() { $this->self = $this; } function __destruct() { throw new Exception('gc'); } }
new T;
$arr = [];
$arr[] = &$arr;
try {
    foreach ($arr as $v) { unset($arr, $v); gc_collect_cycles(); }
} catch (Exception $e) { echo $e->getMessage(), "\n"; }
unset($e);
var_dump(gc_collect_cycles());
class A {
    public ?Fiber $f = null;
    function keep() { $this->f = new Fiber([A::class, 'm']); }
    function m() {}
    function __destruct() { echo "released\n"; }
}
$a = new A; $a->keep(); unset($a);
var_dump(gc_collect_cycles());
