<?php
// php 8.6: an AssertionError made by assert() has the code 1 (E_ERROR).
ini_set('zend.assertions', 1);
function f($v) { assert($v > 1); }
foreach ([fn() => f(1), fn() => assert(false, 'text'), fn() => assert(false, new AssertionError('own'))] as $f) {
    try {
        $f();
    } catch (AssertionError $e) {
        echo $e->getCode(), ' ', $e->getMessage(), ' ', $e->getLine(), "\n";
    }
}
