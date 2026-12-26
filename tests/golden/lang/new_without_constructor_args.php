<?php
// `new` of a class without a constructor lets go of its arguments, in their
// order, before the next one is evaluated.
class D
{
    public function __construct(public $n) {}
    public function __destruct() { echo "~{$this->n} "; }
}
class C { public function __destruct() { echo '~C '; } }
class N {}
function id($x) { return $x; }

new C(new C(new D(3)));
echo "|\n";
$x = id(new C(new C(new D(4)), 1));
echo '| ';
$x = null;
echo "\n";
$x = new N(new N(new D(8)), new D(9));
echo "|\n";
$x = new ('C')(false, new C(1, new D(11)), 5);
echo '| ';
$x = null;
echo "\n";
$x = [new N(new D('a')), print('b ')];
echo "\n";
$x = [new N(new D(1), new D(2), new D(3), new D(4), new D(5), new D(6)), print('b ')];
echo "\n";
$x = new class(new D(12)) {};
echo "|\n";
$kept = new D('kept');
$x = [new N($kept), print('held ')];
$kept = null;
echo "\n";
function f($a)
{
    $x = new C(1, new D('f'));
    echo 'in ';
    return $x;
}
f(1);
echo "|\n";
for ($i = 0; $i < 2; $i++) {
    $x = new N(new D("loop$i"));
    echo "after$i\n";
}
$x = null;
class T { public function __destruct() { echo '~T '; throw new Exception('from T'); } }
try {
    $x = new C(new T, new D('after T'));
} catch (Exception $e) {
    echo $e->getMessage(), "\n";
}
echo "end\n";
