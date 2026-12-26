<?php
// Code compiled in a loop: neither the code nor what its call sites and
// types found stays behind when it is done.
function f(int $x): int { return $x; }
class K { function m(K $k): int { return 1; } static function s(): int { return 1; } }
$k = new K;
$run = function (int $n) use ($k) { for ($i = 0; $i < $n; $i++) { eval('$a = f(1); $a += $k->m($k) + K::s() + strlen("abc"); $a += f($a); $a += count([1]); if ($a < 0) { ' . str_repeat('f(1); $k->m($k); ', 20) . '}'); } return $a; };
$run(2000);
$before = getrusage()['ru_maxrss'];
echo $run(60000), "\n";
$grown = (getrusage()['ru_maxrss'] - $before) / (PHP_OS_FAMILY === 'Darwin' ? 1024 : 1);
echo $grown < 8192 ? "stable\n" : "grew by $grown KiB\n";
