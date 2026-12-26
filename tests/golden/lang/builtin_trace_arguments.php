<?php
// What a trace shows of a builtin's arguments when its body throws: strings as
// converted, what went to an int, float or bool as it was passed.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
$w=function(callable $x){ try{ var_dump($x()); }catch(Throwable $e){echo get_class($e),$e->getMessage(),"\n",$e->getTraceAsString(),"\n"; } };
$w(function(){ return str_repeat(null,-1); });
$w(function(){ return random_int(5.0,null); });
$w(function(){ return array_fill(0,"-1",0); });
$w(function(){ return range(1,2,"0"); });
$w(function(){ return str_repeat(12,true-2); });
$w(function(){ return array_rand([],"1"); });
$w(function(){ return array_chunk([1],0.0); });
$w(function(){ return array_map('str_repeat',["a"],[-1.0]); });
$w(function(){ return array_fill(0, 1.0, null) + array_fill(0, "-1", new stdClass); });
$w(function(){ return explode(null, "b", 5.0); });
$w(function(){ return array_map(fn ($x) => str_repeat($x, -1.0), [null]); });
$w(function(){ return range(1, 5, 0.0); });
$w(function(){ return str_pad(12, "20", "", true); });
$w(function(){ return array_pad([], "99999999999", null); });
set_error_handler(function($n, $m) { echo "[$m]\n"; debug_print_backtrace(); });
$w(function(){ return iconv_strpos("a", "b", "5") . hex2bin(123) . str_repeat("a", false); });
function v($a, $b = 1) { var_dump($a); }
function k($x) { echo "k$x\n"; return $x; }
class C { public $p = []; function __get($n) { echo "get $n\n"; return []; } }
restore_error_handler();
echo "-- [] read by a call that takes values\n";
set_error_handler(function($n, $m) { echo "[$m]\n"; });
$f = 'v'; $c = new C;
$w(function () use ($f) { $f($q['a'][]); });
$w(function () use ($f) { $f($q[k(1)][]); });
$w(function () use ($f) { $f($q[]); });
$w(function () use ($f, $c) { $f($c->zz[]); });
$w(function () use ($f, $c) { $f($c->p['e'][k(2)][]); });
$w(function () use ($f) { $f(k(9), $q['a'][], k(10)); });
