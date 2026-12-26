<?php
// Builtins with parameters by reference, implode() and strtr(), called twice
// from the same place with arguments that fit and ones that do not.
set_error_handler(function ($no, $msg) {
    echo "[$no: $msg]\n";
    return true;
});
class D
{
    public function __construct(public $n)
    {
    }
    public function __destruct()
    {
        echo "~$this->n\n";
    }
    public function __toString(): string
    {
        return "D($this->n)";
    }
}
class T
{
    public int $int = 1;
    public ?array $list = [3, 1, 2];
    public string $str = 's';
    public array $m = [];
}
function attempt(callable $f)
{
    for ($i = 0; $i < 2; $i++) {
        try {
            echo json_encode($f($i)), "\n";
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
            foreach ($e->getTrace() as $t) {
                if (in_array($t['function'], ['array_pop', 'sort', 'implode', 'strtr', 'end', 'usort', 'array_push'])) {
                    echo $t['function'], ' with ', implode(', ', array_map(get_debug_type(...), $t['args'] ?? [])), "\n";
                }
            }
        }
    }
}
$list = [new D('a'), new D('b'), 5, 'six'];
attempt(function ($i) use (&$list) {
    $x = array_pop($list);
    return [count($list), $x];
});
attempt(function ($i) use (&$list) {
    array_pop($list);
    echo "popped\n";
    return count($list);
});
attempt(function ($i) {
    $a = [3, 1, 2];
    $b = $a;
    $r = [sort($a), next($a), end($a), current($b), reset($a), key($a), array_push($a, 7, 8), array_shift($a)];
    array_unshift($b, 'x', [1]);
    return [$r, $a, $b];
});
foreach ([null, 5, 'str', new ArrayObject([1, 2]), new D('object')] as $v) {
    attempt(fn($i) => array_pop($v));
    attempt(fn($i) => sort($v));
    attempt(fn($i) => end($v));
}
unset($v);
attempt(function ($i) {
    end($undefined);
    return $undefined;
});
attempt(function ($i) {
    $n = preg_match('/(\w)(\w)/', 'ab', $m) + preg_match_all('/\w/', 'abc', $all);
    preg_match('/x/', 'x', $GLOBALS['made'], PREG_OFFSET_CAPTURE);
    return [$n, $m, $all, $GLOBALS['made'], preg_match('/(/', 'x', $bad), $bad];
});
$t = new T;
attempt(function ($i) use ($t) {
    sort($t->list);
    array_push($t->list, $i);
    preg_match('/b/', 'abc', $t->m);
    return $t;
});
attempt(function ($i) use ($t) {
    return preg_match('/b/', 'abc', $t->str);
});
attempt(function ($i) use ($t) {
    return str_replace('a', 'b', 'aaa', $t->int) . $t->int;
});
attempt(function ($i) use ($t) {
    return str_replace('a', 'b', 'aaa', $t->str);
});
attempt(function ($i) {
    $a = [3, 1, 2];
    usort($a, function ($x, $y) use (&$a) {
        $a = 'changed';
        return $x <=> $y;
    });
    return $a;
});
attempt(fn($i) => array_pop(array_filter([1, 2, 3])));
$d = new D('sep');
attempt(fn($i) => [
    implode(',', [1, 2.5, true, null, 'x', $d]),
    implode($d, ['a', 'b']),
    implode(['x', new D('elem')]),
    implode(7, [1, 2]),
    implode('', []),
    implode(', ', ['one' => 'alone']),
]);
attempt(fn($i) => implode(',', [[1], 'b']));
attempt(fn($i) => implode(',', 'no array'));
attempt(fn($i) => implode(',', null));
attempt(fn($i) => implode(['a'], ['b']));
attempt(fn($i) => implode(',', [new stdClass]));
attempt(fn($i) => implode(null, ['a', 'b']));
attempt(fn($i) => [strtr('Hello', 'el', 'ip'), strtr('Hi all', ['Hi' => 'Hello', 'all' => $d, '' => 'x']), strtr(12, 1, 2), strtr('', 'a', 'b')]);
attempt(fn($i) => strtr('abc', 'a'));
attempt(fn($i) => strtr('abc', ['a' => 1], 'b'));
attempt(fn($i) => strtr('abc', null, null));
attempt(fn($i) => strtr([], 'a', 'b'));
echo "end\n";
