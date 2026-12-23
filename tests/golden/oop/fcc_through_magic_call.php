<?php
// A first-class callable that goes through __call() or __callStatic(): dump, print_r and callable name.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class W { function __call($n,$a){ return [$n,$a]; } static function __callStatic($n,$a){ return [$n,$a]; } }
class W2 extends W {}
$o = new W2; $f = $o->mag(...); var_dump($f); print_r($f); 
$g = W2::smag(...); var_dump($g); var_dump($g(1), $f(2));
var_dump(is_callable([$o,'zz'], true, $n), $n);
var_dump(is_callable([$o,'zz'], false, $n), $n);
var_dump(is_callable('W2::zz', false, $n), $n);
echo new ReflectionFunction($f);
