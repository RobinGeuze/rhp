<?php
// array_intersect() converts every value first (the second array, the others,
// the first), none when an array is empty; array_walk() and
// http_build_query() given objects; first-class callables as tick functions.
// The directory of the script is not part of the output.
function strip_dir($s) { return str_replace(__DIR__ . '/', '', $s); }
ob_start('strip_dir');
function t($f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
class S {
    function __construct(public $n) {}
    function __toString() {
        echo "[$this->n]";
        return "$this->n";
    }
}
t(fn() => array_keys(array_intersect([new S(1), new S(2), 'x' => new S(1), 1, "2", []], [new S(1), new S(3)], [new S(3), "1"])));
t(fn() => array_intersect([new S(1)], [], [new S(1)]));
t(fn() => array_keys(array_intersect([new S(1), new S(2)])));
t(fn() => array_intersect(['a' => "1", 'b' => 1, 'c' => 1.0, 'd' => "01", 'e' => null, 'f' => true], [1, "", new S(9)]));
// The result is the first array without the others: its next free key and its
// references stay.
$ref = 'r';
foreach ([[], ['r', 5]] as $other) {
    $left = array_intersect([3 => 'a', 7 => &$ref, 9 => 'b'], $other);
    $left[] = 'next';
    var_dump($left);
}
t(fn() => array_intersect([1], 1));
t(fn() => array_intersect(1, [1]));
t(fn() => array_intersect());
$o = new stdClass;
$o->a = 1;
$show = function ($v, $k) { echo "$k=$v\n"; };
t(fn() => array_walk($o, $show));
t(fn() => array_walk_recursive($o, $show));
$o->b = new ArrayObject([1]);
$o->c = [new S(1)];
$o->self = $o;
t(fn() => http_build_query($o));
t(fn() => http_build_query([$o, 1]));
t(fn() => sort($GLOBALS['list'], SORT_LOCALE_STRING));
t(fn() => constant('SORT_LOCALE_STRING'));
t(fn() => defined('SORT_LOCALE_STRING'));
$a = [5, 6];
next($a);
t(fn() => pos($a));
t(fn() => pos([]));
// A deprecation turned into an exception stops the call.
set_error_handler(function ($n, $m) { throw new Exception($m); });
t(fn() => array_walk($o, fn() => print("no")));
t(fn() => http_build_query([new S(1)]));
t(fn() => hexdec(str_repeat('f', 17) . 'z'));
restore_error_handler();

declare(ticks=1) {
    function tick() {
        $GLOBALS['ticks']++;
    }
    class Inv {
        public $n = 0;
        function __invoke() {
            $this->n++;
        }
    }
    $ticks = 0;
    $inv = new Inv;
    register_tick_function(tick(...));
    unregister_tick_function('tick');
    register_tick_function($inv);
    unregister_tick_function($inv(...));
    register_tick_function([$inv, '__invoke']);
    unregister_tick_function($inv);
}
var_dump($ticks, $inv->n);
