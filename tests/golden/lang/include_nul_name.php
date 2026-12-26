<?php
// A name with a NUL is never opened: only "Failed opening" is reported,
// with the name up to the NUL.
ini_set('include_path', '.');
set_error_handler(function ($no, $message) { echo $message, "\n"; });
var_dump(include "no\0thing.php");
var_dump(include_once "no\0thing.php");
var_dump(include "\0");
var_dump(include basename(__FILE__) . "\0");
foreach (['require', 'require_once'] as $how) {
    try {
        $how === 'require' ? require "a\0b" : require_once "a\0b";
    } catch (Error $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
