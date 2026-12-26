<?php
// Functions that return their argument unchanged may share it: writing to
// the result must leave the argument alone, and the other way round.
$s = str_repeat('abc', 2);
$same = [
    'trim' => fn($s) => trim($s),
    'ltrim' => fn($s) => ltrim($s, 'x'),
    'rtrim' => fn($s) => rtrim($s),
    'substr' => fn($s) => substr($s, 0),
    'strtolower' => fn($s) => strtolower($s),
    'strtoupper' => fn($s) => strtoupper(strtoupper($s)),
    'str_replace' => fn($s) => str_replace('x', 'y', $s),
    'str_ireplace' => fn($s) => str_ireplace(['x', 'q'], 'y', $s),
    'preg_replace' => fn($s) => preg_replace('/x/', 'y', $s),
    'preg_replace_callback' => fn($s) => preg_replace_callback('/x/', fn() => 'y', $s),
    'strtr' => fn($s) => strtr($s, ['x' => 'y']),
    'strval' => fn($s) => strval($s),
    'implode' => fn($s) => implode(',', [$s]),
    'explode' => fn($s) => explode(',', $s)[0],
    'strstr' => fn($s) => strstr($s, ''),
];
foreach ($same as $name => $f) {
    $in = $s;
    $out = $f($in);
    $out[0] = '#';
    $in[1] = '%';
    echo $name, ' ', $in, ' ', $out, ' ', $f($s), "\n";
}

// User code that changes the string a function was given.
class S { public function __construct(public $f) {} public function __toString(): string { ($this->f)(); return 'b'; } }
$a = str_repeat('abc', 3);
$list = ['b', &$a, new S(function () use (&$a) { $a = 'gone'; }), &$a];
echo implode('-', $list), "\n";
$a = str_repeat('abc', 3);
echo sprintf('%s %s %s', $a, new S(function () use (&$a) { $a = 'new'; }), $a), "\n";
set_error_handler(function ($no, $msg) use (&$a) { $a = strrev((string) $a); echo $msg, "\n"; return true; });
$a = str_repeat('abc', 3);
$arr = [&$a, [1], &$a];
echo implode(',', $arr), "\n";
$a = 'x' . str_repeat('abc', 3);
echo ord($a), ' ', $a, "\n";

var_dump(strstr('abcabc', 'ca'), strstr('abcabc', 'ca', true), strstr('a', 'ab'), stristr('xABc', 'bC', true));
var_dump(str_ireplace('AB', 'x', 'abAbaB_a', $n), $n, str_replace(['a', 'b'], ['b', 'c'], ['ab', 'k' => 'zz']));
var_dump(strrpos('abcabc', 'bc', -3), strrpos('abcabc', 'bc', 5), stripos('xxABC', 'abc', -3), substr_count('aaaa', 'aa'));
var_dump(sscanf("12 ab\0cd", '%d %s'), function_exists('\strlen'));
