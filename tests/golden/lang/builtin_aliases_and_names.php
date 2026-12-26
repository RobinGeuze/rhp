<?php
// The is_*() names php deprecates warn at every call; a call in a namespace
// keeps the function it first found.
namespace N;
set_error_handler(function ($n, $m, $f, $l) { echo "[$m @$l] "; return true; });
function checks($v) {
    return [is_long($v), is_integer($v), is_double($v), is_int($v), is_float($v), \is_long($v), \is_int($v), sizeof([$v]), \sizeof([])];
}
foreach ([1, 1.5, 'x'] as $v) echo json_encode(checks($v)), "\n";
set_error_handler(function ($n, $m) { throw new \Exception($m); });
foreach ([1, 1.5] as $v) {
    try { checks($v); } catch (\Exception $e) { echo $e->getMessage(), ' ', $e->getLine(), ' ', $e->getTrace()[1]['function'], "\n"; }
}
restore_error_handler(); restore_error_handler();
function late($v) { return [strlen($v), count([$v]), is_string($v), str_repeat($v, 2)]; }
echo json_encode(late('ab')), "\n";
eval('namespace N; function strlen($x) { return "late"; } function count($x) { return "late"; } function is_string($x) { return "late"; } function str_repeat($x, $n) { return "late"; }');
echo json_encode(late('ab')), "\n";
echo json_encode([strlen('ab'), count([1]), is_string('a'), str_repeat('a', 2)]), "\n";
// A namespaced call of one the compiler does not know is an ordinary call.
function trace($x) { foreach (array_slice(debug_backtrace(), 0, 3) as $t) echo $t['function'], '(', json_encode($t['args'] ?? null), ') '; echo "\n"; return $x; }
echo implode(',', array_map('N\trace', ['a', 'b'])), "\n";
class T { function m() { return \array_map(fn($x) => trace($x), ['c']); } }
echo implode(',', (new T)->m()), "\n";
