<?php
// $http_response_header as an argument of a constructor or a static method of an internal class: php knows
// the callee when it compiles the call, so the read is deprecated.
set_error_handler(function ($no, $str, $file, $line) { echo "line $line\n"; });
eval('function a1() { return new ArrayObject($http_response_header[0]); }
function a2() { return new \ArrayObject($http_response_header); }
function a3() { return new Unknown($http_response_header[0]); }
function a4() { return DateTime::createFromFormat($http_response_header[0], 1); }
function a5() { return new stdClass($http_response_header[0]); }
function a6() { return new RecursiveArrayIterator($http_response_header[0]); }
function a7() { return new $x($http_response_header[0]); }');
eval('namespace N; function b1() { return new ArrayObject($http_response_header[0]); }
function b2() { return new \ArrayObject($http_response_header[0]); }
use ArrayObject as X; function b3() { return new X($http_response_header[0]); }');
