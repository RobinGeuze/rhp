<?php
// The bc functions and BcMath\Number's methods and operators side by side.
use BcMath\Number;
function t(callable $f): void {
    try { $r = $f(); echo is_string($r) ? "'$r'" : ($r instanceof Number ? "N($r->value,$r->scale)" : json_encode($r)), "\n"; }
    catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; }
}
foreach (["2", "9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775807", "2.00", "2.5", "99999999999999999999"] as $e) foreach (["1", "0", "-1", "0.1", "10"] as $b) {
 if (in_array($e, ["9223372036854775807","-9223372036854775807","-9223372036854775808"]) && !in_array($b, ["0","10"])) continue; if ($b == "10" && $e == "9223372036854775807") continue; if ($b=="10" && $e[0]=="-") continue;
 echo "$b ** $e: "; t(fn() => bcpow($b, $e, 3)); t(fn() => new Number($b)->pow($e)); t(fn() => new Number($b)->pow($e, 2));
}
foreach (["-7", "0", "1.5"] as $b) foreach (["0","3","4","-1","2.0","1.5"] as $e) foreach (["5", "-5", "0", "5.5"] as $m) { echo "$b,$e,$m: "; t(fn() => bcpowmod($b, $e, $m, 2)); t(fn() => new Number($b)->powmod($e, $m)); }
foreach (["0","-0","-0.00","2","2.0","4","0.0001","-1","1e3"," 1","1 ","1\0","+5","+","+.","..","1.2.3","--1", "00012.500"] as $v) { echo "$v: "; t(fn() => bcsqrt($v, 5)); t(fn() => new Number($v)->sqrt()); t(fn() => new Number($v)->sqrt(3)); t(fn() => bccomp($v, "1", 1)); t(fn() => bcfloor($v)); t(fn() => bcceil($v)); t(fn() => new Number($v)->floor()); t(fn() => new Number($v)->ceil()); t(fn()=>bcadd($v, "0", 2)); t(fn() => new Number($v)); }
foreach (["0", "-0.001", "155.5", "-155.55", "25", "999.99"] as $v) foreach ([-4, -2, -1, 0, 1, 5, PHP_INT_MIN, 2147483648] as $p) foreach (RoundingMode::cases() as $m) {
 if ($p == PHP_INT_MIN && ($m->name == 'AwayFromZero' || str_contains($m->name, 'Infinity'))) continue;
 echo "$v,$p,$m->name: "; t(fn() => bcround($v, $p, $m)); t(fn() => new Number($v)->round($p, $m)); }
foreach (["10","-10","0","1.25","-0.003"] as $a) foreach (["3","-3","0.7","7.000","1000", "0.000"] as $b) foreach ([null, 0, 2, 15] as $s) { echo "$a,$b,$s: ";
 foreach (['add','sub','mul','div','mod','divmod','compare'] as $f) { $g = "bc$f"; if ($f == 'compare') $g = 'bccomp'; t(fn() => $g($a, $b, $s)); t(function() use ($a,$f,$b,$s) { $r = new Number($a)->$f($b, $s); return is_array($r) ? array_map(fn($x) => "$x/$x->scale", $r) : $r; }); }
 foreach (['+','-','*','/','%'] as $o) t(fn() => eval("return new BcMath\Number('$a') $o '$b';"));
 t(fn() => new Number($a) <=> $b);
}
