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
