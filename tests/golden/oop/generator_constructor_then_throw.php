<?php
// A constructor that is a generator has no frame when `new` is done: an
// exception that leaves the function with the `new` is not the
// constructor's, and the object is destructed.
set_error_handler(fn() => true);
eval('class A
{
    public function __construct() { yield 1; }
    public function __destruct() { echo "destruct\n"; }
}');
function made() { $a = new A; throw new Exception('one'); }
function spread() { $a = new A(...[]); throw new Exception('two'); }
function plain() { $a = new A; return 'three'; }
for ($i = 0; $i < 3; $i++) {
    foreach (['made', 'spread', 'plain'] as $f) {
        try { echo $f(), "\n"; } catch (Exception $e) { echo $e->getMessage(), "\n"; }
        unset($e);
    }
}
echo "done\n";
