<?php
// Values for by-reference parameters of calls whose callee is a value: refused as
// the call is made, under Closure::__invoke()'s own name, silent when unpacked.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
function r(&$a){$a.="s";return $a;}
foreach([fn()=>(r(...))(1), fn()=>(r(...))->__invoke(1), fn()=>call_user_func(r(...),1), fn()=>call_user_func_array(r(...),[1]), fn()=>array_map(r(...),[1]),fn()=>(r(...))(...[1]),fn()=>("r")(...[1]), fn()=>(r(...))->__invoke(...[1]), fn()=>r(...[1]), fn()=>(sort(...))(...[[2,1]]), fn()=>(sort(...))->__invoke(...[[2,1]]), fn()=>(array_push(...))([1],2),fn()=>(array_push(...))($q,2),fn()=>(array_push(...))->__invoke($q,2),fn()=>(preg_match(...))('/a/','a',5),fn()=>(array_multisort(...))([1]),
fn()=>[r(...),'__invoke'](1),fn()=>[sort(...),'__invoke']([1]), fn()=>call_user_func([r(...),'__invoke'],1),fn()=>array_walk(...[[1],r(...)]), fn()=>(function(&...$x){return 1;})(1,2),fn()=>(function(&...$x){return 1;})->__invoke(1,2), function(){$f=sort(...);$a=[2,1];$f($a);return $a;}, function(){$f=sort(...);$a=[2,1];$f->__invoke($a);return $a;},function(){$f=sort(...);$a=[[2,1]];$f(...$a);return $a;},function(){$f=r(...);$a=[1];$f(...$a);return $a;},function(){$f=r(...);$a=[1];$f->__invoke(...$a);return $a;}, function(){$f=r(...); return $f(strlen("a"));}, function(){$f=r(...); return $f($f());}] as $i=>$f) { echo $i," "; try { echo json_encode($f()),"\n"; } catch(Error $e) { echo $e->getMessage(),"\n",$e->getTraceAsString(),"\n"; }}
echo "-- a traversable unpacked into a builtin\n";
$gen = function (...$v) { yield from $v; };
var_dump(array_push(...$gen([2, 1], 1)), array_pop(...$gen([1, 2])), array_splice(...$gen([1, 2, 3], 1)), end(...$gen([1, 2, 3])), settype(...$gen('5', 'integer')), preg_match(...$gen('/a/', 'a', 3)));
$f = 'array_push'; var_dump($f(...$gen([2, 1], 1)));
echo "-- bools from comparison callbacks\n";
$gt = fn ($a, $b) => $a > $b; $a = [1, 2, 3]; $b = [2, 3];
var_dump(array_udiff($a, $b, $gt) === array_udiff($a, $b, fn ($a, $b) => $a <=> $b));
foreach (['array_uintersect', 'array_diff_ukey', 'array_intersect_ukey', 'array_diff_uassoc', 'array_intersect_uassoc', 'array_udiff_assoc', 'array_uintersect_assoc'] as $f) echo $f, json_encode($f($a, $b, $gt)), "\n";
echo json_encode(array_udiff_uassoc($a, $b, $gt, $gt)), json_encode(array_uintersect_uassoc($a, $b, $gt, $gt)), "\n";
set_error_handler(function ($n, $m) { throw new Exception($m); });
try { array_udiff($a, $b, $gt); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
