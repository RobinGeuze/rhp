<?php
// While a builtin runs, its arguments stay what they were passed: the
// callback sees them on the trace, whatever it does to the caller's
// variables or however deep it calls.
function args($t) { return json_encode(array_map(fn($f) => ($f['class'] ?? '') . $f['function'] . json_encode(array_map(fn($a) => is_object($a) ? get_class($a) : $a, $f['args'] ?? [])), $t)); }
function show() { echo args(array_slice(debug_backtrace(), 1, -1)), "\n"; }
function deep($n) { $a = $b = $c = $d = [$n]; return $n ? deep($n - 1) + count($a) : strlen(str_repeat('x', 3)); }
function run($arr, $s) {
    $r = array_map(function ($x) use (&$arr, &$s) {
        $arr = ['changed']; $s .= '!';
        show();
        deep(50);
        return implode('-', array_map(function ($y) use ($x) { show(); return $x . $y; }, [7, 8]));
    }, $arr);
    echo json_encode([$r, $arr, $s]), "\n";
    $r = preg_replace_callback('/[ab]/', function ($m) use (&$s) { $s = 'gone'; show(); return strtoupper($m[0]) . strlen($m[0]); }, $s . 'ab', 5);
    echo json_encode([$r, $s]), "\n";
    $n = 0;
    $r = array_reduce([1, 2, 3], function ($c, $i) use (&$n) { $n += count([$c, $i]); return $c + max($i, min(5, $n)); }, 10);
    echo $r, ' ', $n, "\n";
    // An exception through two builtins.
    try {
        array_map(fn($x) => array_filter([$x], fn($y) => throw new Exception("at $y")), [5]);
    } catch (Exception $e) { echo $e->getMessage(), ' ', args(array_slice($e->getTrace(), 0, -1)), "\n"; }
    // A generator and a fiber leave the builtin half way.
    $f = new Fiber(function () { return array_map(function ($x) { $y = Fiber::suspend([$x, count([1, 2])]); show(); return $y; }, ['p', 'q']); });
    $got = [$f->start()];
    deep(30);
    $got[] = $f->resume('one'); deep(30); $f->resume('two');
    echo json_encode([$got, $f->getReturn()]), "\n";
    // An error handler sees the call, too.
    set_error_handler(function ($no, $m) { echo $m, ' ', args(array_slice(debug_backtrace(), 1, -1)), "\n"; return true; });
    echo json_encode([array_combine(['k'], [1]), str_repeat('ab', 2.5), iconv_strlen("ab"), array_sum([1, 'x'])]), "\n";
    restore_error_handler();
}
run(['v', 'w'], 'str');
function gen() { $x = array_map(fn($v) => $v * 2, [yield 1, yield 2]); yield $x; yield count(yield 3); }
$g = gen(); foreach ([10, 20, 30, [1, 2, 3]] as $v) { echo json_encode($g->current()), ' '; $g->send($v); } echo json_encode($g->current()), "\n";
// exit() inside a callback: the shutdown function still runs.
register_shutdown_function(function () { echo count([1, 2]), " shutdown\n"; });
array_map(function ($x) { echo "exit\n"; exit; }, [[1], [2]]);
