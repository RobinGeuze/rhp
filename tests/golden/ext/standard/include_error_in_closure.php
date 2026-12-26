<?php

ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
set_include_path('.');

// An include that fails in a closure is reported as include(), also when the
// closure is in a method.

class A
{
    public static function f()
    {
        return (function () {
            return @include '/nope/x.php';
        })();
    }

    public static function g()
    {
        return (function () {
            set_error_handler(function ($n, $m) {
                echo "[$n] $m\n";
                return true;
            });
            include '/nope/x.php';
            include_once '/nope/y.php';
            (fn ($p) => include $p)('/nope/z');
            fopen('/nope/w', 'r');
            restore_error_handler();
        })();
    }

    public function h()
    {
        include '/nope/r';
    }
}
A::g();
A::f();
echo error_get_last()['message'], "\n";
include '/nope/q';
(new A)->h();
(function () {
    include '/nope/s';
})();
