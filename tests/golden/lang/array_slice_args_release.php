<?php

// call_user_func_array($f, array_slice($array, INT, $length)) frees the
// array and the length before the call: what is not passed goes first.
class D {
    function __construct(public $n) {}
    function __destruct() { echo "~{$this->n} "; }
    function m(...$a) { echo 'm '; return $this; }
}
function mk($n) { return new D($n); }
function ls() { return [mk('b'), mk('c'), mk('d')]; }
function sh(...$a) { echo 'sh '; }
call_user_func_array('sh', array_slice(ls(), 1, 2)); echo "|1\n";
call_user_func_array('sh', array_slice(ls(), 0, 1)); echo "|2\n";
call_user_func_array('sh', array_slice(ls(), 1)); echo "|3\n";
call_user_func_array('sh', array_slice(ls(), 0, -1)); echo "|4\n";
call_user_func_array([mk('a'), 'm'], array_slice(ls(), 1, 1)); echo "|5\n";
$x = ls();
call_user_func_array('sh', array_slice($x, 1, 2)); echo '. '; $x = null; echo "|6\n";
call_user_func_array(function (...$a) { echo 'in '; $a = null; echo 'out '; }, array_slice(ls(), 1, 2)); echo "|7\n";
try { call_user_func_array('sh', array_slice([mk('q')], 0, [mk('w')])); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
unset($e);
try { call_user_func_array('sh', array_slice(mk('q'), 0, mk('w'))); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
unset($e);
echo "end\n";
