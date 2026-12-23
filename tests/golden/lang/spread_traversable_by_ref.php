<?php
// Unpacking a Traversable into by-reference parameters warns, for every kind of call.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class A { function byRef(&$a, &...$r){ $a=5; } static function s(&$a){$a=1;} function v($a, &$b){ } }
function g(&$a){} 
$o = new A; $o->byRef(...new ArrayIterator([1])); A::s(...new ArrayIterator([1])); g(...new ArrayIterator([1])); $f='g'; $f(...new ArrayIterator([1]));
$o->v(1, ...new ArrayIterator([1])); $m='byRef'; $o->$m(...new ArrayIterator([1,2]));
class B { function __construct(&$x){} } new B(...new ArrayIterator([1]));
(function(&$x){})(...new ArrayIterator([1])); (function(){ yield 1; });
$o->byRef(...(function(){ yield 1; })());
$x=[1]; $o->byRef(...$x); var_dump($x);
