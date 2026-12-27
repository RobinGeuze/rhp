<?php
// The destructor of an uncaught throwable throws: reported before the
// shutdown functions, which still run.
ob_start(fn($s) => str_replace(__DIR__ . "/", "", $s));
class Inner extends Exception { public function __destruct() { echo "D\n"; throw new Inner2("from destruct".$this->message); } }
class Inner2 extends Exception { public function __destruct() { echo "D2\n"; throw new Exception("from destruct2".$this->message); } }
register_shutdown_function(function () { echo "shutdown\n"; });
function f(){ throw new Inner("inner"); }
f();
