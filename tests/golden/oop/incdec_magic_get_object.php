<?php
// `++` through &__get on an object: the unchanged copy goes back to the
// property, and the deprecation this raises reaches no handler.
set_error_handler(function ($n, $m) { echo "$m\n"; });
class C {
    public $bar;
    function __construct() { $this->bar = new stdClass; }
    function &__get($x) { return $this->bar; }
}
class S extends C { function __set($n, $v) { echo "set $n\n"; } }
foreach ([C::class, S::class] as $k) {
    foreach (['$c->foo++;', '--$c->foo;', '$c->foo += 1;'] as $code) {
        $c = new $k;
        try { eval($code); } catch (Error $e) { echo $e->getMessage(), "\n"; }
        var_dump($c);
    }
}
