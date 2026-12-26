<?php
// Each shutdown function's exceptions reach the handler before the next function runs.
class T { function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; throw new Exception("from $this->n"); } }
set_exception_handler(function ($e) { echo "handler: ", $e->getMessage(), "\n"; });
register_shutdown_function(function () { $x = new T('first'); echo "first\n"; });
register_shutdown_function(function () { echo "second\n"; throw new Exception('second'); });
$b = new T('b');
echo "end\n";
