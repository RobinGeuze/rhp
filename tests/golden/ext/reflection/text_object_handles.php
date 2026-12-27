<?php
// The texts of reflection leave the free object handles as they were.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function test($a, $b = 1, $c = "") {}
class C { function m($a, $b) {} public $p; public $q; const A = 1; const B = 2; }
$f = new ReflectionFunction('test');
function ids($x) { $o = [new stdClass, new stdClass, new stdClass, new stdClass]; echo $x, ' ', implode(',', array_map('spl_object_id', $o)), "\n"; }
ids('start'); (string)$f; ids('func'); (string)new ReflectionMethod('C', 'm'); ids('method'); (string)new ReflectionClass('C'); ids('class'); $f->getParameters(); ids('params'); (string)new ReflectionProperty('C', 'p'); ids('prop'); (string)new ReflectionParameter('test', 0); ids('param'); (string)new ReflectionExtension('ctype'); ids('ext'); (new ReflectionClass('C'))->getMethods(); ids('methods'); (string)new ReflectionClass('ArrayObject'); ids('internal');
$f->getNumberOfRequiredParameters(); ids('n'); (string) new ReflectionClassConstant('C', 'A'); ids('const'); (string)(new ReflectionFunction(fn(int $x): ?C => 1))->getReturnType(); ids('type');
