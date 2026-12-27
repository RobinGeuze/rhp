<?php
// Calls of functions with parameters by reference, with a variadic one, and
// with more arguments than parameters.
set_error_handler(function ($no, $msg) {
    echo "[$no: $msg]\n";
    return true;
});
class D
{
    public function __construct(public string $n)
    {
    }
    public function __destruct()
    {
        echo '~', $this->n, "\n";
    }
    public function __toString()
    {
        return "D($this->n)";
    }
}

echo "by reference\n";
function set(&$a, $b = 5)
{
    $old = $a;
    $a = $b;
    return $old;
}
for ($i = 0; $i < 3; $i++) {
    $x = $i;
    var_dump(set($x), $x, set($x, 'b'), $x);
    set($new[$i], $i * 2);
}
var_dump($new);
set($unknown);
var_dump($unknown);
$list = [1, 2, 3];
foreach ($list as $k => $_) {
    set($list[$k], $k * 10);
}
echo json_encode($list), "\n";
function typed(int &$n, ?array &$a, string &...$rest)
{
    $n++;
    $a[] = $n;
}
function typed2(int &$n, ?array &$a)
{
    $n .= '1';
    $a[] = $n;
}
foreach ([1, '2', 2.0, 2.5, 'x', null, [], new D('no int')] as $n) {
    $arr = null;
    try {
        typed2($n, $arr);
        var_dump($n);
        echo json_encode($arr), "\n";
    } catch (TypeError $e) {
        echo preg_replace('/, called.*/', '', $e->getMessage()), "\n";
    }
}
unset($n);
$n = 1;
$s = 2;
$a = [];
typed($n, $a, $s);
var_dump($s);
function &give(array &$from, $k)
{
    return $from[$k];
}
for ($i = 0; $i < 2; $i++) {
    $got = &give($list, 1);
    $got = "set$i";
    echo json_encode($list), "\n";
}
unset($got);
function value()
{
    return 4;
}
for ($i = 0; $i < 2; $i++) {
    echo set(value()), "\n";
    try {
        $f = 'set';
        echo $f(4), "\n";
    } catch (Error $e) {
        echo $e->getMessage(), "\n";
    }
}
// The variable's object goes when the callee replaces it.
for ($i = 0; $i < 2; $i++) {
    $o = new D("replaced $i");
    set($o, null);
    echo "after\n";
}
function swap(&$a, &$b)
{
    [$a, $b] = [$b, $a];
}
$p = 'p';
$q = new D('q');
swap($p, $q);
swap($p, $p);
echo $p, ' ', $q, "\n";
class P
{
    public int $n = 1;
    public $free;
    public static $s = 1;
    public function by(&$x)
    {
        $x .= get_class($this);
        return $this;
    }
    public static function st(&$x, ...$more)
    {
        $x = count($more);
    }
}
$obj = new P;
for ($i = 0; $i < 2; $i++) {
    try {
        set($obj->n, 'not a number');
    } catch (TypeError $e) {
        echo $e->getMessage(), "\n";
    }
    set($obj->n, '12');
    set($obj->free, "f$i");
    set(P::$s, "s$i");
    var_dump($obj->n, $obj->free, P::$s);
    $str = 'x';
    $obj->by($str)->by($str);
    P::st($str2, 1, 2, $i);
    var_dump($str, $str2);
}

echo "variadic\n";
function rest($first, ...$rest)
{
    $given = func_get_args();
    array_unshift($rest, 'new');
    $first = 'changed';
    return [count($given), func_num_args(), $rest, func_get_args()];
}
for ($i = 0; $i < 2; $i++) {
    echo json_encode([rest(1), rest(1, 2), rest(1, 2, [3], 'four')]), "\n";
}
function ints(string $s, int ...$n)
{
    var_dump($n);
}
for ($i = 0; $i < 2; $i++) {
    try {
        ints('a', 1, '2', 3.0);
        ints('a', 1, 'x', 3.0);
    } catch (TypeError $e) {
        echo preg_replace('/, called.*/', '', $e->getMessage()), "\n";
    }
    try {
        ints();
    } catch (ArgumentCountError $e) {
        echo preg_replace('/ in .* on line \d+/', '', $e->getMessage()), "\n";
    }
}
function keeps(...$all)
{
    $local = new D('local');
    $all = null;
    echo "body\n";
}
function hands($a, ...$all)
{
    return $all[1];
}
for ($i = 0; $i < 2; $i++) {
    keeps(new D('one'), new D('two'));
    echo hands(new D('a'), new D('b'), new D('c'))->n, "\n";
    hands(new D('d'), new D('e'), new D('f'));
    echo "--\n";
}
function thrower($a, ...$all)
{
    throw new Exception('thrown');
}
function surplus($a)
{
    $a = 'changed';
    throw new Exception(json_encode(func_get_args()));
}
for ($i = 0; $i < 2; $i++) {
    foreach (['thrower', 'surplus'] as $f) {
        try {
            $f(1, 'two', [3]);
        } catch (Exception $e) {
            echo $e->getMessage(), ' ', json_encode($e->getTrace()[0]['args'] ?? null), "\n";
        }
        try {
            $f == 'thrower' ? thrower(1, new D('traced')) : surplus(1, new D('more'));
        } catch (Exception $e) {
            echo count($e->getTrace()[0]['args'] ?? []), "\n";
        }
        unset($e);
    }
}
function undefined_rest(...$a)
{
    var_dump($a);
}
for ($i = 0; $i < 2; $i++) {
    $r = 'ref';
    $ref = &$r;
    undefined_rest($nope, $ref);
    unset($ref, $r);
}

echo "callbacks\n";
$by = function (&$v, $k, ...$more) use (&$seen) {
    $v = "$v:$k";
    $seen .= count($more);
};
$arr = ['a' => 1, 'b' => 2];
for ($i = 0; $i < 2; $i++) {
    array_walk($arr, $by, 'extra');
    $by($arr['a'], 'k');
    echo json_encode($arr), $seen, "\n";
    echo implode(',', array_map(fn($x, ...$r) => $x . count($r), [1, 2], [3, 4], [5, 6])), "\n";
    call_user_func_array($by, [&$arr['b'], 'c', 1, 2]);
    call_user_func_array('set', [&$arr['c'], new D('kept')]);
    echo $arr['c'], ' ', $seen, "\n";
    unset($arr['c']);
}
function filters($hook, $value, ...$args)
{
    global $calls;
    if (!isset($calls[$hook])) {
        $calls[$hook] = 0;
    }
    $calls[$hook]++;
    array_unshift($args, $value);
    return $args[count($args) - 1];
}
for ($i = 0; $i < 3; $i++) {
    echo filters("h$i", 'v', $i, 'last'), filters('h0', "only$i"), "\n";
}
echo json_encode($calls), "\n";
function many(&$r, $a, $b = [1], ...$c)
{
    static $n = 0;
    $r = ++$n . count($c) . json_encode($b);
}
many($r, 1);
echo $r, "\n";
many($r, 1, 2, 3);
echo $r, "\n";
many(a: 1, r: $r);
echo $r, "\n";
echo "end\n";

echo "superglobals\n";
function none()
{
    return isset($_GET['none']);
}
function counts($a = 1, ...$more)
{
    $_GET['n'] = ($_GET['n'] ?? 0) + $a + count($more);
    return $_GET['n'] . $GLOBALS['q']->n;
}
function noparams()
{
    return func_num_args();
}
class G
{
    public function read(string $name): ?string
    {
        $_ENV[$name] ??= new D("env $name");
        return isset($_ENV[$name]) ? $_ENV[$name]->n : null;
    }
}
$g = new G;
for ($i = 0; $i < 3; $i++) {
    var_dump(none(), none(1, 2), noparams(1, new D('extra')), counts(), counts(2, 3, 4), $g->read("x$i"));
    var_dump(array_map(fn($k) => count($_GET), [1, 2]));
}
unset($_ENV['x1']);
$_GET = [];
var_dump(counts());
echo "end\n";
