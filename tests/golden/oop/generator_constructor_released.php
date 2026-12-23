<?php
// A constructor that is a generator: `new` drops the generator.
set_error_handler(function ($n, $m) { echo $m, "\n"; return true; });
eval('class A
{
    public function __construct($n = 0) { echo "never\n"; yield 1; }
    public function __destruct() { echo "destruct\n"; }
}');
new A(1);
echo "after 1\n";
$a = new A(2);
$a = null;
echo "after 2\n";
$a = new A(n: 3);
unset($a);
echo "after 3\n";
$a = new A(...[4]);
$a = 0;
echo "after 4\n";
$c = 'A';
(new $c(5));
echo "after 5\n";
$r = new ReflectionClass('A');
$r->newInstance(6);
echo "after 6\n";
$r->newInstanceArgs([7]);
echo "after 7\n";
new class(8) extends A {};
echo "after 8\n";
class B extends A { function __construct($n) { parent::__construct($n); echo "B\n"; } }
new B(9);
echo "after 9\n";
function f() { $x = new A(10); echo "in f\n"; }
f();
echo "after 10\n";
