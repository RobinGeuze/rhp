<?php
// A callable that one builtin has checked names something else, or nothing
// that may be called, for the code its callback runs.
error_reporting(E_ALL & ~E_DEPRECATED);

class Owner {
    private function p() { echo "Owner::p\n"; Other::call($GLOBALS['c']); }
    function run() { $GLOBALS['c'] = [$this, 'p']; array_map($GLOBALS['c'], [1]); }
}
class Other {
    static function call($c) {
        foreach ([
            fn() => $c(),
            fn() => call_user_func($c),
            fn() => array_map($c, [1]),
            fn() => Closure::fromCallable($c)(),
            fn() => iterator_apply(new ArrayIterator([1]), $c),
        ] as $f) {
            try { $f(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
        }
        var_dump(is_callable($c));
    }
}
(new Owner)->run();

class A {
    static function m() { echo 'A::m '; B::go($GLOBALS['s']); }
    static function run($s) { array_map($s, [1]); }
}
class B {
    static function m() { echo 'B::m '; }
    static function go($s) {
        call_user_func($s);
        array_map($s, [1]);
        array_filter([1], $s);
        iterator_apply(new ArrayIterator([1]), $s);
        $a = [1, 2];
        usort($a, $s);
        Closure::fromCallable($s)();
        try { $s(); } catch (Error $e) { echo $e->getMessage(); }
        echo "\n";
    }
}
$s = 'self::m';
A::run($s);

// The same from a fiber the callback starts.
class F {
    static function m() { echo 'F::m '; (new Fiber([B::class, 'go']))->start($GLOBALS['s']); }
    static function run($s) { array_map($s, [1]); }
}
F::run($s);

// A method registered for the end keeps its class.
class R {
    private static function hidden() { echo "R::hidden\n"; }
    static function m() { echo static::class, "::m\n"; }
    static function register() {
        register_shutdown_function('self::m');
        register_shutdown_function('static::m');
        register_shutdown_function([self::class, 'hidden']);
    }
}
class R2 extends R {}
R2::register();
echo "end\n";
