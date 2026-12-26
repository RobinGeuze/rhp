<?php
// `new` makes the object before it finds that the constructor cannot be
// called: the object takes a handle, and is freed without its destructor.
class P {
    const C = 1;
    public $c = self::C;
    private function __construct() {}
    function __destruct() { echo "destructed\n"; }
}
class Q { public $c = NOPE; private function __construct() {} }
function ids() { $a = new stdClass; $b = new stdClass; return spl_object_id($a) . spl_object_id($b); }
foreach (['P', 'Closure', 'Directory', 'Q'] as $c) {
    echo ids();
    try { new $c; } catch (Error $e) { echo ' ', $e->getMessage(), ' ', spl_object_id($e), ' '; }
    echo ids(), "\n";
    unset($e);
}
try { $x = new P; } catch (Error $e) { echo isset($x) ? 'set' : 'unset', ' ', spl_object_id($e), ' ', ids(), "\n"; }
