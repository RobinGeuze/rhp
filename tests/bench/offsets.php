<?php
// A tokenizer that walks one long string by offset (SQL and template
// lexers): what a call costs must not depend on the subject's length.
$sql = str_repeat("SELECT `a`, 'text', 12.5 FROM tab WHERE x = :id AND y IN (1, 2) -- é\n", 3000);
$len = strlen($sql);
$n = 0;
$re = '~\G(?:(?<space>\s+)|(?<word>\w+)|(?<quoted>`[^`]*`|\'[^\']*\')|(?<comment>--[^\n]*)|(?<other>.))~u';
for ($pos = 0; $pos < $len; $pos += strlen($m[0])) {
    preg_match($re, $sql, $m, PREG_UNMATCHED_AS_NULL, $pos);
    $n += count($m);
}
for ($pos = 0; $pos < $len; $pos += 7) {
    $n += substr_compare($sql, 'SELECT', $pos, 6) === 0 ? 1 : 0;
    $n += strspn($sql, 'abc', $pos, 3) + strcspn($sql, ',', $pos, 9);
    $n += stripos($sql, 'e', $pos > 100 ? $pos - 100 : 0) & 3;
    $n += substr_count($sql, 'E', $pos, 1);
    $n += str_starts_with($sql, 'select') ? 1 : 0;
    $n += strncmp($sql, 'SELECT', 6) + strrpos($sql, 'S', -10) % 3;
    $n += unpack('C', $sql, $pos)[1];
}
echo $n, "\n";
