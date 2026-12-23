<?php
// Values passed to by-reference parameters of builtins, by position and by name.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
function t($f){ try { var_dump($f()); } catch (Throwable $e) { echo get_class($e),": ",$e->getMessage(),"\n"; } }
t(fn() => array_walk(callback: fn($v) => 1, array: new stdClass));
t(fn() => array_walk(new ArrayObject([1]), fn($v)=>1));
t(fn() => array_push(new stdClass, 1));
t(fn() => sort([1]));
function mk(){ return [3,1]; }
t(fn() => sort(mk()));
t(fn() => sort(array: mk()));
t(fn() => sort(flags: 1, array: mk()));
t(fn() => array_walk(array: mk(), callback: fn($v)=>1));
t(function(){ $x=[2,1]; sort(flags: 0, array: $x); return $x; });
