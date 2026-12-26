<?php
// A closure's WeakMap entries go before what the closure holds.
class Dtor {
    public function __construct(public string $id) {}
    public function __destruct() { echo $this->id, "\n"; }
}
$map = new WeakMap();
$inner = function () {};
$outer = function () use ($inner) {};
$map[$inner] = new Dtor('inner');
$map[$outer] = new Dtor('outer');
unset($inner);
echo "unset\n";
unset($outer);
echo "end\n";
function g(WeakMap $map) {
    $a = fn() => 1;
    $b = fn() => $a;
    $map[$a] = new Dtor('a');
    $map[$b] = new Dtor('b');
    unset($a);
    $b = null;
    echo "returned\n";
}
g($map);
