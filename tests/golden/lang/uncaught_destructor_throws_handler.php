<?php
// The destructor of a throwable that the exception handler took throws, in
// {main} and in a shutdown function: a fatal error of its own.
ob_start(fn($s) => str_replace(__DIR__ . "/", "", $s));
register_shutdown_function(function () { echo "shutdown\n"; throw new Inner('x');});
register_shutdown_function(function () { echo "shutdown2\n"; });
class Inner extends Exception { public function __destruct() { echo "D\n"; throw new Exception("from destruct".$this->message); } }
set_exception_handler(function($e){ echo "H ", $e->getMessage(), "\n"; });
throw new Inner("inner");
