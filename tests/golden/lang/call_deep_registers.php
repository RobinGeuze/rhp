<?php
// Calls that need more registers than one piece of the register stack holds:
// going up and down over its end keeps every variable, also when a frame
// with a large register file lies across it, a reference points into it, or
// an exception leaves many frames at once.
$vars = implode(' ', array_map(fn($i) => "\$v$i = \$n + $i;", range(0, 199)));
$sum = implode(' + ', array_map(fn($i) => "\$v$i", range(0, 199)));
eval("function wide(\$n) { $vars if (\$n > 0) { \$r = wide(\$n - 1); } else { \$r = 0; } return (\$r + $sum) % 1000003; }");
echo wide(3), ' ', wide(120), ' ', wide(400), ' ', wide(90), "\n";
function down($n, array $keep, &$ref) { $a = "a$n"; $b = [$n, $a]; $ref++; $local = $n; $l = &$local; $x = $n ? down($n - 1, $b, $l) : 'end'; return $n % 2500 == 0 ? "$x|$a,$b[1],$local" : $x; }
$c = 0;
echo down(10000, [], $c), " $c\n";
for ($i = 0; $i < 3; $i++) { foreach ([1360, 1370, 1380, 2730, 2740] as $d) { $c = 0; down($d, [], $c); echo $c; } } echo "\n";
function boom($n, $s) { $o = [$s, $n]; $t = $s . $n; if (!$n) throw new Exception($t); $r = boom($n - 1, $s); return $r . $t . count($o); }
for ($i = 0; $i < 3; $i++) { try { boom(4000 + $i, 's'); } catch (Exception $e) { echo $e->getMessage(), count($e->getTrace()), "\n"; } unset($e); }
function ge($n) { if ($n > 0) { yield $n; yield from ge($n - 1); } }
function through($n) { return $n ? through($n - 1) : array_sum(iterator_to_array(ge(50), false)); }
echo through(3000), ' ', through(10), "\n";
$fibers = [];
for ($i = 0; $i < 5; $i++) { $f = $fibers[] = new Fiber(function ($i) { $z = 0; down(300 * $i, [], $z); $q = Fiber::suspend($z); $z = 0; down(700, [], $z); return "$i:$q:$z"; }); echo $f->start($i), ' '; }
foreach (array_reverse($fibers) as $k => $f) { $f->resume("r$k"); echo $f->getReturn(), ' '; } echo "\n";
function cb($n) { return $n ? array_map(fn($x) => cb($n - 1) + $x, [1])[0] : 0; }
echo cb(200), "\n";
