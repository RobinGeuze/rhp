<?php
// An object whose constructor call failed before it ran is not destructed.
class C { function __construct(public $a) {} function __destruct() { echo "~C\n"; } }
function t($f) { try { $f(); echo "ok\n"; } catch (Error $e) { echo get_class($e), ': ', preg_replace('~ in \S+ on line \d+~', '', $e->getMessage()), "\n"; } }
$c = 'C';
t(fn() => new C); t(fn() => new $c); t(fn() => new C(...[])); t(fn() => new C(b: 1)); t(fn() => new $c(...['z' => 1]));
t(fn() => (new ReflectionClass('C'))->newInstance()); t(fn() => (new ReflectionClass('C'))->newInstanceArgs(['z' => 1]));
t(fn() => new C(1));
