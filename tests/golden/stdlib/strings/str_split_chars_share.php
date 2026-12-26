<?php
// php's one-character strings exist once: splitting into characters costs
// the array's slots, not a string per byte (Symfony's JSON lexer counts on it).
$s = str_repeat("0,\0\xff", 25000);
$m = memory_get_usage();
$a = str_split($s);
var_dump(memory_get_usage() - $m < 3 * 1024 * 1024);
var_dump(count($a), implode('', $a) === $s);

// Equal elements stay independent.
$b = str_split('aba');
$b[0][0] = 'x';
$b[1] .= '!';
$r = &$b[2];
$r[1] = 'z';
var_dump($b, str_split("a\0b"), str_split(''), str_split('abcde', 2));
