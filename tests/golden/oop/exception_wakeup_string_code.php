<?php
// Exception::__wakeup() keeps an int or string code, drops others.
set_error_handler(function ($n, $m) { echo $m, "\n"; return true; });
class E1 extends Exception { public function __construct($c) { $this->code = $c; $this->message = 'm'; } }
class E2 extends Error { public function __construct($c) { $this->code = $c; $this->message = 'm'; } }
foreach (['HY000', 7, null, [1], 1.5] as $c) {
    var_dump(unserialize(serialize(new E1($c)))->getCode(), unserialize(serialize(new E2($c)))->getCode());
}
