<?php
// An exit() from the exception handler, which no code called, is a bailout:
// objects are still destructed, but the finally blocks of suspended
// generators do not run.
class D { public $n; function __construct($n) { $this->n = $n; } function __destruct() { echo "~{$this->n} "; } }
function gen() { try { $q = new D('held'); yield 1; } finally { echo 'finally '; } }
$g = gen(); $g->current(); $g = null; echo "freed before\n";
$g = gen(); $g->current();
$d = new D('d');
set_exception_handler(function ($e) { echo 'handler '; exit; });
throw new Exception('1');
