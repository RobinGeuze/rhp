<?php
// An argument is refused before a later one is evaluated.
set_error_handler(function ($n, $m) { echo "[$m] "; return true; });
function e($x) { echo "e", json_encode($x), " "; return $x; }
function f($a, $b = 1, $c = 3) {}
function r(&$a, $b, $c = 0) {}
class A {
    function m($a, &$b, $c = 1) {}
    static function s(&$a, $b, $c = 1) {}
}
$a = new A;
foreach ([
    fn() => f(?, zork: e(1), b: e(2)),
    fn() => f(?, zork: ?, b: e(2)),
    fn() => f(e(1), ?, a: e(2), c: e(3)),
    fn() => f(?, a: ?, c: e(3)),
    fn() => r(5, ?, e(2)),
    fn() => r(e(5), ?, e(2)),
    fn() => r(b: ?, a: 5, c: e(2)),
    fn() => r(b: ?, a: e(5), c: e(2)),
    fn() => $a->m(?, 5, e(2)),
    fn() => $a->m(?, e(5), e(2)),
    fn() => A::s(5, ?, e(2)),
    fn() => sort(e([3])[0], ?, e(3)),
    fn() => preg_match("a", ?, e("x"), e(3)),
    fn() => preg_match("a", ?, 5, e(3)),
    fn() => strlen(?, e(3)),
    fn() => $a->$u(?, e(1)),
    fn() => null->foo(?, e(1)),
    fn() => null->foo(...),
    fn() => $a->$u(...),
    fn() => [$a, $u](?),
    fn() => [null, 'foo'](...),
] as $i => $c) {
    echo $i, ": ";
    try { $c(); echo "ok\n"; } catch (Throwable $e) { echo get_class($e), " ", $e->getMessage(), "\n"; }
}

// The callback of call_user_func comes first too, on its own line.
$u = 'nofn';
foreach ([
    fn() => call_user_func($u, e(1)),
    fn() => call_user_func(
        $u,
        e(1)),
    fn() => call_user_func(['A', 'nope'], e(1)),
    fn() => call_user_func(e('strlen'), e('abc')),
    fn() => call_user_func($undef, e(1)),
    fn() => call_user_func_array($u, [e(1)]),
    fn() => call_user_func_array($u,
        [
            e(1)]),
    fn() => call_user_func_array('strlen', e(1)),
    fn() => call_user_func('parent::x', e(1)),
    fn() => call_user_func('nofn2', e(1)),
    fn() => call_user_func(...)($u, e(1)),
] as $i => $c) {
    echo $i, ": ";
    try { echo json_encode($c()), "\n"; } catch (Throwable $e) { echo $e->getLine() - 40, " ", $e->getMessage(), "\n"; }
}
