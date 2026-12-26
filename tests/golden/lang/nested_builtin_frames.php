<?php
// A builtin called by another builtin is an [internal function] frame.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class T { function __toString(): string { debug_print_backtrace(); return "x"; } }
array_map('array_map', ['strlen'], [[new T]]);
array_map('call_user_func', ['strlen'], [new T]);
call_user_func('call_user_func', 'strlen', new T);
call_user_func_array('array_map', ['strlen', [new T]]);
try { array_map('array_map', ['strlen'], [[[]]]); } catch (Error $e) { echo $e; }
