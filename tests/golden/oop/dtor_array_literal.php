<?php
// An array literal that sets a key twice releases the first value there.
class D {
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
}
function f() {
    $x = [new D(1), 0 => 1];
    echo "1\n";
    $x = ['a' => new D(2), 'a' => new D(3)];
    echo "2\n";
    $x = ['a' => new D(4), ...['a' => 1, 'b' => 2]];
    echo "3\n";
    $r = 5;
    $x = ['a' => [new D(5)], 'a' => &$r];
    echo "4\n";
    $x = [[new D(6)], [new D(7)], 0 => null, 1 => fn() => 1];
    echo "5\n";
    $k = 'a';
    $x = [$k => new D(8), "a" => 2, ...['c' => new D(9)], ...['c' => 1]];
    echo "6\n";
}
f();
echo "end\n";
