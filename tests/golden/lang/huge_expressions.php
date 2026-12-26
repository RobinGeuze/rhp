<?php
// Expressions far larger than a frame's registers or the native stack.
$a = 1;
$s = 'x';
echo eval('return $a' . str_repeat('+$a', 40000) . ';'), "\n";
echo strlen(eval('return $s' . str_repeat('.$s', 40000) . ';')), "\n";
echo strlen(eval('return "' . str_repeat('$s ', 70000) . '";')), "\n";
echo count(eval('return [' . str_repeat('strtoupper($s),', 70000) . '];')), "\n";
var_dump(eval('return $a' . str_repeat('&&$a', 5000) . ';'));
$nested = eval('return ' . str_repeat('[', 2000) . '$a' . str_repeat(']', 2000) . ';');
for ($depth = 0; is_array($nested); $depth++) { $nested = $nested[0]; }
echo $depth, "\n";
try { eval('return ' . str_repeat('[', 20000) . str_repeat(']', 20000) . ';'); } catch (ParseError $e) { echo $e->getMessage(), "\n"; }

// Operands, arguments and arms that are not constant.
$rep = fn($f) => implode(',', array_map($f, range(0, 39999)));
$x = 39999;
$tests = [
    'match' => 'return match ($x) {' . $rep(fn($i) => "$i => \"v\" . \$x") . '};',
    'match conditions' => 'return match ($x) {' . $rep(fn($i) => "\$x - $i - 1") . ' => 1, default => 2};',
    'switch' => 'switch ($x) {' . str_replace(',', '', $rep(fn($i) => "case \$x - $i - 1: return 1;")) . '} return 3;',
    'arguments' => '$f = fn(...$a) => count($a); return $f(' . $rep(fn($i) => "\$x + $i") . ');',
    'named arguments' => '$f = fn(...$a) => count($a); return $f(' . $rep(fn($i) => "a$i: \$x") . ');',
    'known function' => 'return max(' . $rep(fn($i) => '$x') . ', ' . $rep(fn($i) => '$x') . ', 50000);',
    'method' => 'return (new ArrayObject([5]))->offsetGet(...)(0) + (new class { function m(...$a) { return count($a); } })->m(' . $rep(fn($i) => '$x') . ');',
    'list' => '[' . $rep(fn($i) => "\$l[$i]") . '] = range(0, 39999); return $l[39999];',
];
foreach ($tests as $name => $code) echo $name, ': ', eval($code), "\n";
