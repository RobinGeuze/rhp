<?php
// The frame of a frameless call names its function before its place.
class A {
    function __toString() {
        foreach ([debug_backtrace(), debug_backtrace(DEBUG_BACKTRACE_IGNORE_ARGS), (new Exception)->getTrace()] as $t) {
            foreach ($t as $f) echo implode(',', array_keys($f)), ' ';
            echo "\n";
        }
        return 'x';
    }
}
trim(new A);
strlen(new A);
str_replace('a', new A, 'b');
$f = 'trim';
$f(new A);
in_array('q', [new A]);
spl_autoload_register(function ($c) { echo $c, ': ', implode(',', array_keys(debug_backtrace()[1])), "\n"; });
class_exists('No');
