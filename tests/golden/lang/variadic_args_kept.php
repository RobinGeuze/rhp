<?php
class T { public $v = 1; }
function f(...$r){ $r[0]='changed'; (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); var_dump(func_get_args()); $r=null; (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); var_dump(func_get_args(), func_num_args());}
f(1,'b'); f();
function g($a,...$r){ $r=[]; (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); var_dump(func_get_args()); }
g(1,2,3); g(1,...['x'=>2]); g(1,2,...['x'=>2]);
function g2(...$r){ $r['x']=5; $r[]=6; unset($r[0]); (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); var_dump(func_get_args()); }
g2(1,2,...['x'=>2]); g2(1); g2();
function h(&...$r){ $r[0]='c'; $r=[];(function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); var_dump(func_get_args()); }
h($q,$z);
function ii($a, int ...$r){ var_dump($r); (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); var_dump(func_get_args());}
ii("1","2","3");
class S { function __toString(){ return 's'; } }
function ss(string ...$r){ var_dump($r); (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); }
ss(new S, 5);
try { ii(1,2,"x"); } catch (TypeError $e) { echo strstr($e->getMessage(), ", called", true),"\n", $e->getTrace()[0]['function'], json_encode($e->getTrace()[0]['args']),"\n"; }
function th(...$r){ $r=[]; throw new Exception; } try { th(1,2); } catch (Exception $e) { echo $e->getTrace()[0]['function'], json_encode($e->getTrace()[0]['args']),"\n"; }
function gen(...$r){ $r=[]; yield func_get_args(); (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); }
foreach (gen(1,2) as $x) var_dump($x);
function h2(){ $a=[1]; $b=&$a[0]; return $a; }
function s(...$r){ var_dump($r); } s(...h2());
function rs(&...$r){ var_dump($r); } $arr=h2(); rs(...$arr);
function v(...$r){ $r=[1]; $x=new T;  }
function w(...$r){  $r=[]; } $t=new T; w($t); w(new T);
function sens($a, #[SensitiveParameter] ...$r){ $r=[]; (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); } sens(1,2,3);
call_user_func_array('g', [1,2,3,'k'=>4]);
class M { function __invoke(...$a){ $a=5; (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); } static function __callStatic($n,$a){ $a=[]; (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); } }
array_map(new M,[1],[2]); M::foo(1,2);
function rec(...$r) { array_shift($r); if ($r) rec(...$r); else (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); } rec(1,2,3);
function ref2(...$r) { foreach ($r as &$v) $v++; unset($v); (function() { foreach (array_slice(debug_backtrace(), 1) as $f) echo $f['function'], ' ', json_encode($f['args'] ?? null), "\n"; })(); var_dump($r); } ref2(1,2);
