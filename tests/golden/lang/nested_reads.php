<?php
// Reads and isset() of elements of elements, of variables and properties,
// and unset() of one: with every kind of container and key.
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
        echo "~$this->n\n";
    }
}
class AA implements ArrayAccess
{
    public function offsetExists($k): bool
    {
        echo "exists($k) ";
        return $k != 'no';
    }
    public function offsetGet($k): mixed
    {
        echo "get($k) ";
        return $k == 'arr' ? ['x' => 'from get'] : "got $k";
    }
    public function offsetSet($k, $v): void
    {
        echo "set($k) ";
    }
    public function offsetUnset($k): void
    {
        echo "unset($k)\n";
    }
}
class C
{
    public $a = ['k' => ['x' => 1, 'null' => null, 5 => 'five', '' => 'empty'], 's' => 'string', 'i' => 7, 'n' => null, 'b' => true];
    public ?array $typed = ['k' => ['x' => 't']];
    private $magic = ['k' => ['x' => 'magic']];
    public $undef;
    public function __get($n)
    {
        echo "__get($n) ";
        return ['k' => ['x' => 'got']];
    }
    public function __isset($n)
    {
        echo "__isset($n) ";
        return true;
    }
    public function reads($k, $x)
    {
        $r = [
            $this->a[$k][$x] ?? 'default',
            isset($this->a[$k][$x]),
            isset($this->a[$k]),
            empty($this->a[$k][$x]),
            isset($this->a[$k][$x][0]),
            $this->a[$k]['x'] ?? 'none',
            isset($this->a['k'][$x]) ? 'yes' : 'no',
            !isset($this->a[$k]['null']) && !isset($this->undef[$k]),
        ];
        if (isset($this->a[$k][$x]) && $this->a[$k][$x] === 1) {
            $r[] = 'one';
        }
        return $r;
    }
    public function plain($k, $x)
    {
        return $this->a[$k][$x];
    }
    public function drop($k, $x)
    {
        unset($this->a[$k][$x], $this->a[$x], $this->typed[$k]);
        unset($this->a[$k]);
        return count($this->a) . count($this->typed);
    }
}
$c = new C;
foreach (['k', 's', 'i', 'n', 'b', 'gone', 5, '5'] as $k) {
    foreach (['x', 'null', 5, '5', '', 0, null, 1.5, true, -1] as $x) {
        echo json_encode([$k, $x, $c->reads($k, $x)]), "\n";
        try {
            var_dump($c->plain($k, $x));
        } catch (Error $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
try {
    isset($c->a[[]]['x']);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
echo $c->magic['k']['x'], ' ', isset($c->magic['k']['y']) ? 'set' : 'not set', ' ', $c->none['k']['x'], "\n";

echo "variables\n";
$inner = ['x' => 'by ref'];
$v = ['r' => &$inner, 'o' => new AA, 'c' => $c, 'str' => 'abc', 'd' => ['d' => new D('kept')]];
for ($i = 0; $i < 2; $i++) {
    echo $v['r']['x'], ' ', $v['o']['arr']['x'], ' ', $v['c']->typed['k']['x'], ' ', $v['str'][1], ' ', $v['d']['d']->n, "\n";
    var_dump(isset($v['o']['no']['x']), isset($v['o']['arr']['x']), isset($v['str'][1][0]), isset($v['str'][9]), isset($v['none']['x']['y']));
    var_dump($v['r']['none'] ?? $v['none']['x'] ?? $v['o']['q']);
    echo $v['none']['x'], '|', $v['r']['none'], '|', $undefined['x']['y'], "\n";
    $x = $v['d'];
    $x = $x['d'];
    $x = null;
}
function temp()
{
    return ['a' => ['b' => new D('temporary')], 'c' => ['d' => 'e']];
}
echo temp()['c']['d'], "\n";
echo isset(temp()['a']['b']) ? 'set' : 'not set', "\n";
echo temp()['a']['b']->n, "\n";
$x = temp()['a'];
$x = 5;
echo "after\n";

echo "unset\n";
$copy = $v['c']->a;
for ($i = 0; $i < 2; $i++) {
    echo $c->drop('k', $i ? 'null' : 'x'), "\n";
}
echo json_encode($copy), "\n";
$u = ['a' => new D('first'), 'b' => new D('second'), 'r' => &$inner, 3 => 'three', 'arr' => [1, 2]];
$shared = $u;
unset($u['a']);
unset($shared['a']);
echo "one gone\n";
$key = '3';
unset($u[$key], $u['none'], $u['arr'][0], $u['r']['x'], $u[1.0], $u[true]);
unset($u[null]);
echo json_encode($u), json_encode($inner), "\n";
foreach ($u as $k => &$w) {
    echo $k, "\n";
    if ($k === 'b') {
        unset($u['r']);
    }
}
unset($w);
function &refs(array &$a)
{
    unset($a['b']);
    return $a;
}
refs($shared);
echo count($shared), "\n";
$s = 'string';
$o = new AA;
unset($o['gone'], $undef['x']);
try {
    unset($s[0]);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
class R
{
    public function __construct(public readonly array $a, public private(set) array $p = ['x' => 1])
    {
    }
}
$r = new R(['x' => 1]);
for ($i = 0; $i < 2; $i++) {
    foreach (['a', 'p'] as $p) {
        try {
            if ($p == 'a') {
                unset($r->a['x']);
            } else {
                unset($r->p['x']);
            }
        } catch (Error $e) {
            echo $e->getMessage(), "\n";
        }
    }
}
$GLOBALS['made'] = ['x' => ['y' => 1]];
function globals()
{
    global $made, $new;
    $new[] = $made['x']['y'] ?? 'none';
    unset($made['x']['y'], $GLOBALS['made']['x']);
    return isset($made['x']) ? 'set' : 'not set';
}
echo globals(), globals(), json_encode([$made, $new]), "\n";
$lit = 'k';
for ($i = 0; $i < 2; $i++) {
    $l = ['a' => new D("lit $i"), $lit => &$lit, 'a' => 'again', 2 => $i, null => 'null', 1.7 => 'float', '2' => 'two', 'n' => $nope];
    echo json_encode($l), "\n";
}
echo "end\n";
