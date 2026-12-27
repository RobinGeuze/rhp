<?php
// foreach by value into variables that are references: aliases see each
// value, and what the variable held goes at its turn.
class D
{
    public function __construct(public $n)
    {
    }
    public function __destruct()
    {
        echo "~$this->n ";
    }
}
class T
{
    public int $int = 0;
    public ?string $str = null;
}
// (The script's own variables.)
foreach ([1, 'two', 3.5, null, [4]] as $k => $v) {
    echo $k, json_encode($v), json_encode($GLOBALS['v']), ' ';
}
echo "\n";
function f()
{
    $a = [1, 2, 3];
    foreach ($a as &$v) {
        $v *= 2;
    }
    foreach ($a as $v) {
        echo $v, ' ';
    }
    echo json_encode($a), "\n";
    unset($v);
    $alias = &$v;
    $keys = &$k;
    foreach (['a' => new D(1), 'b' => new D(2), 'c' => 'str', 'd' => new D(3)] as $k => $v) {
        echo $keys, '=', is_object($alias) ? $alias->n : $alias, ' ';
        if ($k == 'b') {
            $alias = null;
        }
    }
    echo "\n";
    $v = null;
    echo "\n";
    // One cell for the key and the value.
    $k = &$v;
    foreach (['x' => 1, 'y' => 2] as $k => $v) {
        echo json_encode([$k, $v]);
    }
    echo "\n";
    unset($k, $v, $alias, $keys);
    // The array itself is the variable.
    $r = &$list;
    $list = [1, [2, 3], 4];
    foreach ($list as $list) {
        echo json_encode([$list, $r]);
    }
    echo "\n";
}
f();
f();
function g(T $t, array $a)
{
    $k = &$t->str;
    $v = &$t->int;
    try {
        foreach ($a as $k => $v) {
            echo json_encode($t);
        }
    } catch (TypeError $e) {
        echo $e->getMessage();
    }
    echo "\n";
}
$t = new T;
g($t, [1, '2', 'k' => 3.0]);
g($t, [5, 'x']);
unset($t);
foreach ([new D('last'), 1] as $v) {
    echo 'turn ';
}
echo "\nend\n";
