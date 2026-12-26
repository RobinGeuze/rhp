<?php
// A destructor that throws as the exception handler returns: the exception is the handler's.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
class T { function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; throw new Exception("from $this->n"); } }
class D { function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; } }
set_exception_handler(function ($e) {
    echo get_class($e), ' ', $e->getMessage(), "\n";
    $x = new T('handler');
});
$a = new T('a');
$b = new D('b');
function z($arg) { $l = new T('l'); throw new Exception('main'); }
z(new D('arg'));
