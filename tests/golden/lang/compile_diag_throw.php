<?php
// An error handler that throws on a compile diagnostic: the file does not
// run, but its classes and functions are declared.
ob_start(fn($o) => str_replace(__DIR__ . '/', '', $o));
set_error_handler(function ($n, $m, $f, $l) { echo $m, "\n"; foreach (debug_backtrace() as $t) echo '#', $t['function'][0] === '{' ? 'handler' : $t['function'], ' ', basename($t['file'] ?? '?'), ' ', $t['line'] ?? '?', "\n"; });
include __DIR__ . '/compile_diag_throw.inc';
function g() { eval('function readonly() {}
class Dq3 { function __construct() { return 3; } }'); }
g();
set_error_handler(function ($n, $m, $f, $l) { throw new Exception($m); });
echo "--\n";
try { include __DIR__ . '/compile_diag_throw2.inc'; } catch (Exception $e) {
    echo $e->getMessage(), " ", basename($e->getFile()), ":", $e->getLine(), " ";
    echo implode(',', array_map(fn($t) => $t['function'][0] === '{' ? 'handler' : $t['function'], $e->getTrace())), "\n";
}
var_dump(class_exists('Ds'), class_exists('Ds2'), function_exists('dsf'));
try { eval('class let {}'); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
var_dump(class_exists('let'));
try { eval('class Dq { function f(int $x = null) {} }'); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
