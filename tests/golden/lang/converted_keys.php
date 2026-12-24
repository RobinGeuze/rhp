<?php
// A key that is no int or string is converted, with its diagnostic, before the
// element is looked up; a handler that copies or replaces the array then stops
// the write.
set_error_handler(function($n,$m,$f,$l){ echo "$m:$l\n"; });
$a = [];
$a[1.5] += 1;
$a[2.5] = $u;
$a[1.5]++;
$a[7.5]++;
$a[9.5][2.5] = 3;
$b = [];
$b[1.5][2.5] = $u;
$b[1.5][3.5] .= 'x';
$b[null][1.5] = $u;
$b[4.5][null] = $u;
$b[1e20] = 1;
$b[NAN] ??= 4;
$c = null; $c[1.5] = 1;
$s = 'abc'; $s[1.5] = 'x'; 
$o = new ArrayObject; $o[1.5] = 2;
var_dump($a, $b, $c, $s, $o);
set_error_handler(function($n,$m,$f,$l){ echo "$m:$l\n"; $GLOBALS['z'] = $GLOBALS['a']; });
function g($k, $v = 1) { global $a; $a = null; $r = $a[$k] = $v; var_dump($r, $a); $a = [rand(1,1)]; $a[$k] = $v; var_dump($a); unset($a);}
g(1.5); g(null);
function h($k) { global $a; $a = [rand(1,1)]; $r = $a[$k] = $u; var_dump($r, $a); $a = [rand(1,1)]; $r = $a[$k] += 1; var_dump($r, $a); $a = [rand(1,1)]; $r = $a[$k]['x'] = 1; var_dump($r, $a); $a = [[rand(1,1)]]; $r = $a[0][$k] = 1; var_dump($r, $a); $a = [rand(1,1)]; $r = $a[$undef] = 1; var_dump($r, $a); $a = [rand(1,1)]; $r = $a[] = $undef; var_dump($r, $a); $a = [rand(1,1)]; $r = $a['q'] .= 'x'; var_dump($r, $a); $a = [rand(1,1)]; $r = $a[0] = $undef; var_dump($r, $a); }
h(1.5); h(null);
