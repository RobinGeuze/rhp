<?php
// A subject found to be valid UTF-8 is not checked again: an offset inside
// a character, a write, and an invalid string must still be noticed.
$s = str_repeat("h\u{e9}llo ", 3);
$run = function (string $re, string $s, int $at = 0): void {
    $r = preg_match($re, $s, $m, PREG_OFFSET_CAPTURE, $at);
    echo json_encode([$r, $r ? $m[0][1] : null, preg_last_error_msg()]), "\n";
};
$run('/l+/u', $s);
$run('/l+/u', $s, 7);
$run('/l+/u', $s, 2);
$run('/l+/u', $s, 3);
$t = $s;
$t[1] = "\xff";
$run('/l+/u', $t);
$run('/l+/u', $s);
$run('/l+/u', $t . $s);
$u = $s;
$u .= "\xc3";
$run('/l+/u', $u);
$run('/l+/', $u);
$run('/l+/u', $s . "\u{20ac}", strlen($s) + 1);
var_dump(mb_check_encoding($s, 'UTF-8'), mb_check_encoding($t, 'UTF-8'), mb_check_encoding($s, 'ASCII'));
$s[1] = 'e';
var_dump(mb_check_encoding($s, 'UTF-8'));
$run('/l+/u', $s);

// Offset by offset, with other patterns in between and inside a callback.
$src = "SELECT a, 'b' FROM t";
for ($pos = 0, $out = []; $pos < strlen($src); $pos += strlen($m[0])) {
    preg_match('/\G(?:(?<w>\w+)|(?<q>\'[^\']*\')|(?<o>.))/u', $src, $m, PREG_UNMATCHED_AS_NULL, $pos);
    $out[] = isset($m['w']) ? 'w' : (isset($m['q']) ? 'q' : 'o');
    preg_match('/x/u', $src);
}
echo implode($out), "\n";
echo preg_replace_callback('/(\w)(\w*)/', function ($m) use (&$src) {
    $src .= '!';
    preg_match('/(.)(.)?(.)?/', $m[2] . 'zz', $n);
    return strtoupper($m[1]) . $n[1] . count($n);
}, $src), "\n", $src, "\n";

// The subject is also the variable the groups go to.
$v = 'abcabc';
var_dump(preg_match('/b(c)/', $v, $v), $v);
$v = 'abcabc';
var_dump(preg_match_all('/b(c)/', $v, $v), count($v));
$v = 'none';
var_dump(preg_match('/b(c)/', $v, $v), $v);
