<?php
// __call() on a temporary: its arguments are released before the object.
class D {
    function __construct(public $n) {}
    function __destruct() { echo "~{$this->n} "; }
}
class M extends D {
    function __call($n, $a) { echo "$n "; }
    static function __callStatic($n, $a) { echo "$n "; }
}
(new M('o'))->foo(new D('k'), new D('l'));
echo "\n";
M::bar(new D('k'), new D('l'));
echo "\n";
function ids() { $l = []; for ($i = 0; $i < 5; $i++) $l[] = new stdClass; echo implode(',', array_map('spl_object_id', $l)), "\n"; }
class N { function __call($n, $a) {} }
(new N)->foo(new stdClass);
ids();
