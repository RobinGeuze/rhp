<?php
// array_column() on objects: __isset() that creates the property, __get() by reference, hooks.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class A { private $d=['x'=>1,'k'=>'kk']; function __isset($n) { echo "isset $n\n"; $this->$n = 'made'; return true; } function &__get($n) { echo "get $n\n"; return $this->d[$n]; } }
class B { private $d=['x'=>1,'k'=>'kk']; function __isset($n) { echo "isset $n\n"; return isset($this->d[$n]); } function &__get($n) { echo "get $n\n"; return $this->d[$n]; } }
var_dump(array_column([new A, new B], 'x', 'k')); var_dump(array_column([new B, new B], 'x'));
class C { public int $u; public $p { get { echo "hook\n"; return 4; } } private $z=1; }
var_dump(array_column([new C], 'u'), array_column([new C], 'p'), array_column([new C], 'z')); 
