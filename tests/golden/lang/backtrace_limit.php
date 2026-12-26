<?php
// debug_backtrace()'s $limit: the innermost frames, of functions, builtins
// that call back (frameless calls are not counted), generators and fibers.
function show($t) {
    return implode(' ', array_map(fn($f) => ($f['class'] ?? '').($f['type'] ?? '').str_replace(__DIR__.'/', '', $f['function']).':'.($f['line'] ?? '-').(isset($f['args']) ? '('.count($f['args']).')' : ''), $t))."\n";
}
function all($what) {
    echo "$what\n";
    for ($n = 0; $n <= 9; $n++) {
        echo " $n ", show(debug_backtrace($n % 2 ? DEBUG_BACKTRACE_IGNORE_ARGS : 0, $n));
    }
    return true;
}
class A {
    function deep($n, $f) { return $n ? $this->deep($n - 1, $f) : $f('deep'); }
    static function map($f) { return array_map($f, ['map']); }
    function __toString() { all('string'); return 'a'; }
    function gen() { yield all('generator'); }
    function from() { yield from $this->gen(); }
}
$a = new A;
$a->deep(6, 'all');
A::map(fn($x) => call_user_func_array('all', [$x]));
function frameless($a) { return str_contains($a, 'a') && in_array('x', [$a]); }
frameless($a);
foreach ($a->from() as $v);
$list = [2, 1];
usort($list, fn($a, $b) => all('usort') ? 0 : 1);
$f = new Fiber(function () use ($a) { $a->deep(2, 'all'); Fiber::suspend(); $a->deep(1, 'all'); });
function start($f) { $f->start(); }
start($f);
$f->resume();
