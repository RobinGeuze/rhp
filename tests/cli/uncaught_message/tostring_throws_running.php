<?php
// Reported while code runs: a warning about what __toString() threw, and the
// message without its text.
class E extends Exception { public function __toString(): string { throw new E('again'); } }
class F extends Exception { public function __toString(): string { throw new RuntimeException('inner'); } }
class D {
    function __construct(private $e) {}
    function __debugInfo() { throw $this->e; }
}
register_shutdown_function(function () {
    register_shutdown_function(fn() => var_dump(new D(new E('handled'))));
    set_error_handler(function ($no, $msg) { echo "handler: $msg\n"; });
});
register_shutdown_function(fn() => var_dump(new D(new F('first'))));
var_dump(new D(new E('first')));
