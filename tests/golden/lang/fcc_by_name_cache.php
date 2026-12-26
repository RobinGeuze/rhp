<?php
// Which spellings of a function name share the one cached closure.
namespace N;
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
function f($c){ try { return ($c ? 'strlen' : 'x')(...); } catch (\Throwable $e) { return $e->getMessage(); } }
var_dump(f(true), f(false));
var_dump(('str'.'len')(...) === \strlen(...));
var_dump('strlen'(...) === strlen(...), 'strlen'(...) === 'strlen'(...));
for ($i=0;$i<2;$i++) { $z[] = strlen(...); $y[]='strlen'(...); $x[]=($i<5?'strlen':'x')(...); $w[]=('str'.'len')(...); }
var_dump($z[0]===$z[1], $y[0]===$y[1], $x[0]===$x[1], $w[0]===$w[1]);
