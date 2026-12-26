<?php
// A string of one byte is mostly the interned one; joining with a constant
// '' allocates a new one.
$a = chr(97);
$empty = trim(' ');
$l = [$a, $a . '', '' . $a, $a . $empty, $empty . $a, "$a", $a . $a];
debug_zval_dump($l);
debug_zval_dump(unserialize(serialize($l[1])));
// Not when the variable keeps its string, nor for a number.
$a = 'q';
$a .= '';
$r = ['x' => 'q'];
$r['x'] .= '';
$i = 5;
$n = 5;
$n .= '';
debug_zval_dump([$a, $r['x'], $i . '', $n]);
