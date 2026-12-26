<?php
// What the VM does in one step on its straight line (a foreach over an
// array, `===` with a literal, the end of a call), and where it must not.
class D
{
    public function __construct(public string $n, public mixed $held = null)
    {
    }
    public function __destruct()
    {
        echo '~', $this->n, "\n";
    }
}

echo "foreach\n";
foreach (['a' => new D('one'), 'b' => new D('two'), 3 => 'x'] as $k => $v) {
    echo $k, ' ', is_object($v) ? $v->n : $v, "\n";
}
// The variable's old value goes as the next one comes.
$v = new D('old');
foreach ([1, new D('three'), [new D('four')], 5] as $v) {
    echo gettype($v), "\n";
}
echo "after\n";
// The same variable for both.
foreach (['p' => 1, 'q' => [2]] as $same => $same) {
    var_dump($same);
}
// Into references, an element that is one, holes.
$list = [1, 2, 3, 4, 5];
unset($list[1], $list[4]);
$r = 7;
$list[2] = &$r;
$ref = &$target;
$kref = &$ktarget;
foreach ($list as $kref => $ref) {
    echo $ktarget, '=', $target, ' ';
    $r = 9;
}
echo "\n";
class T
{
    public int $n = 0;
}
$t = new T;
$n = &$t->n;
try {
    foreach ([1, '2', 'x'] as $n) {
        var_dump($t->n);
    }
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
unset($n);
// The array the variable itself held.
$own = [[1, [2, new D('five')]], 6];
foreach ($own as $own) {
    echo json_encode($own), "\n";
}
foreach ($own2 = [] as $never) {
}
var_dump(isset($never));

echo "identical\n";
function kinds($x)
{
    return [
        $x === null, $x === false, $x === true, $x === 0, $x === 'a', $x === 0.0, $x === '',
        $x !== null, $x !== false, $x !== true, $x !== 0, $x !== 'a', $x !== 0.0, $x !== '',
        null === $x, 'a' === $x, $x === [], $x === [1],
    ];
}
foreach ([null, false, true, 0, 1, 'a', '', 0.0, -0.0, NAN, [], [1], new D('six'), fn() => 1] as $x) {
    echo implode('', array_map('intval', kinds($x))), "\n";
}
$x = null;
$by = &$x;
set_error_handler(function ($no, $msg) {
    echo $msg, "\n";
});
var_dump($x === null, $by !== null, $undef === null, $undef !== false);
// A temporary goes before the branch is taken.
if (new D('seven') === null) {
    echo "never\n";
} else {
    echo "else\n";
}
if ([new D('eight')] !== false) {
    echo "then\n";
}
$z = (new D('nine') === 'x') ? 'yes' : 'no';
echo $z, "\n";
echo match (true) {
    new D('ten') === null => 'null',
    default => 'default',
}, "\n";

echo "orders\n";
foreach ([[1, 2], [2, 2], [3, 2], [1.5, 2.5], [NAN, 1.0], ['a', 'b'], ['1', '01'], [true, false], [null, null]] as [$a, $b]) {
    echo implode('', array_map('intval', [$a < $b, $a <= $b, $a > $b, $a >= $b, $a == $b, $a != $b, $a === $b, $a !== $b])), ' ', $a <=> $b, "\n";
}

echo "returns\n";
function holds($first, $second)
{
    $third = new D('third');
    $string = str_repeat('s', 3);
    $list = [new D('in list'), $first];
    return $second;
}
echo holds(new D('first'), new D('second'))->n, "\n";
echo "--\n";
class M
{
    public function run($a)
    {
        $local = new D('local', $a);
        $again = $local;
        return strlen($a->n);
    }
    public function __destruct()
    {
        echo "~M\n";
    }
}
echo (new M)->run(new D('arg')), "\n";
$c = function ($a) use ($t) {
    $b = new D('closure local');
    return $a;
};
$c(new D('unused'));
echo $c(new D('used'))->n, "\n";
unset($c);
function many()
{
    $a1 = $a2 = $a3 = $a4 = $a5 = $a6 = $a7 = $a8 = $a9 = new D('shared');
    $b1 = [$a1]; $b2 = [$b1]; $b3 = &$b2; $c1 = new D('last', $a1);
    unset($a1);
}
many();
echo "end\n";
