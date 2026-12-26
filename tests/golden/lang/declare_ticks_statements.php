<?php
// No tick after a plain or a reference assignment.
declare(ticks=1);
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
function tk(){ static $n=0; echo "t", ++$n, "\n"; }
register_tick_function('tk');
$a = 1;
$b = &$a;
$a += 2;
$a++;
echo "x\n";
[$q,$r] = [1,2];
$z->x ?? null;
$arr['x'] = 1;
$o = new stdClass; $o->p = 5; $o->p = &$a;
const FOO = 1;
if ($a) { $a = 2; echo 1; }
function g(){ $x = 1; return $x; }
g();
static $u = 5;
global $gg;
while ($a-- > 0) $k = 1;
unset($k);
