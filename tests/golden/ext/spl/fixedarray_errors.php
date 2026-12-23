<?php
// Offsets and errors of the native SplFixedArray handlers and methods.
set_error_handler(function ($n, $m) { echo "  [$n] $m\n"; return true; });
function show(string $what, callable $f): void {
    echo $what, ': ';
    try { $r = $f(); echo var_export($r, true), "\n"; } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
class Sub extends SplFixedArray {}
$fp = fopen('php://memory', 'r');
$keys = ['int' => 1, 'negative' => -1, 'large' => 3, 'max' => PHP_INT_MAX, 'min' => PHP_INT_MIN, 'numeric' => '1', 'plus' => '+1', 'zeros' => '01', 'space' => ' 1', 'neg0' => '-0', 'word' => 'a',
    'empty' => '', 'float' => 1.0, 'fraction' => 1.7, 'negfrac' => -0.5, 'huge' => 1e30, 'nan' => NAN, 'inf' => INF, 'true' => true, 'false' => false, 'null' => null, 'array' => [], 'object' => new stdClass, 'closure' => fn() => 1];
foreach (['SplFixedArray', 'Sub'] as $c) {
    echo "=== $c\n";
    foreach ($keys as $name => $k) {
        $a = new $c(3); $a[0] = 'zero'; $a[1] = 'one';
        echo "-- $name\n";
        show('read', fn() => $a[$k]);
        show('offsetGet', fn() => $a->offsetGet($k));
        show('isset', fn() => isset($a[$k]));
        show('empty', fn() => empty($a[$k]));
        show('offsetExists', fn() => $a->offsetExists($k));
        show('coalesce', fn() => $a[$k] ?? 'default');
        show('write', function () use ($a, $k) { $a[$k] = 'w'; return $a->toArray(); });
        show('offsetSet', function () use ($a, $k) { $a->offsetSet($k, 'o'); return $a->toArray(); });
        show('unset', function () use ($a, $k) { unset($a[$k]); return $a->toArray(); });
        show('offsetUnset', function () use ($a, $k) { $a->offsetUnset($k); return $a->toArray(); });
    }
}
$a = new Sub(3);
show('resource', function () use ($a, $fp) { $s = new SplFixedArray((int) $fp + 1); $s[$fp] = 'r'; return $s[$fp]; });
show('append', function () use ($a) { $a[] = 1; });
show('nested append', function () use ($a) { $a[][] = 1; });
show('nested write', function () use ($a) { $a[0][] = 1; return $a->toArray(); });
show('nested array write', function () use ($a) { $a[0] = [1]; $a[0][0] = 2; $a[0]['x']['y'] = 2; return $a->toArray(); });
show('nested object', function () use ($a) { $a[1] = new stdClass; $a[1]->p = 1; $a[1]->q[] = 2; return $a[1]; });
show('nested array access', function () use ($a) { $a[2] = new ArrayObject([1]); $a[2][] = 2; $a[2][0]++; return count($a[2]); });
show('nested unset', function () use ($a) { unset($a[0][0]); return $a[0]; });
show('reference to element', function () use ($a) { $r = &$a[0]; $r = 'changed'; return $a[0]; });
show('reference to object', function () use ($a) { $r = &$a[1]; $r = 'changed'; return $a[1]; });
show('reference out of range', function () use ($a) { $r = &$a[5]; });
show('assign reference', function () use ($a) { $v = 1; $a[0] = &$v; });
show('assign reference over object', function () use ($a) { $v = 1; $a[1] = &$v; });
show('assign reference out of range', function () use ($a) { $v = 1; $a[7] = &$v; });
show('append reference', function () use ($a) { $v = 1; $a[] = &$v; });
show('foreach by reference', function () use ($a) { foreach ($a as &$v) { $v = 1; } });
show('increment', function () use ($a) { $a[0] = 1; $a[0]++; ++$a[0]; $a[0] += 5; $a[0] .= 'x'; $a[0] ??= 'n'; $a[2] = null; $a[2] ??= 'set'; return [$a[0], $a[2]]; });
show('increment out of range', function () use ($a) { $a[9]++; });
show('coalesce out of range', function () use ($a) { $a[9] ??= 1; });
show('chain', function () use ($a) { $a[0] = $a[2] = [1, 2]; return [$a[0][1], $a[2][5] ?? 'none', isset($a[0][1]), empty($a[0][7])]; });
show('swap', function () use ($a) { [$a[0], $a[1]] = [1, 2]; [$a[0], $a[1]] = [$a[1], $a[0]]; return [$a[0], $a[1]]; });
show('constructor', fn() => new SplFixedArray(-1));
show('constructor string', fn() => new SplFixedArray('x'));
show('setSize', fn() => $a->setSize(-1));
show('constructed twice', function () { $a = new SplFixedArray(2); $a->__construct(5); $b = new SplFixedArray(); $b->__construct(3); return [$a->getSize(), $b->getSize()]; });
show('fromArray negative', fn() => SplFixedArray::fromArray([-1 => 1]));
show('fromArray string', fn() => SplFixedArray::fromArray(['a' => 1]));
show('fromArray overflow', fn() => SplFixedArray::fromArray([PHP_INT_MAX => 1]));
show('fromArray holes', fn() => SplFixedArray::fromArray([3 => 'c', 1 => 'a'])->toArray());
show('fromArray values', fn() => SplFixedArray::fromArray(['x' => 'c', 1 => 'a'], false)->toArray());
show('fromArray class', fn() => get_class(Sub::fromArray([1])));
show('fromArray references', function () { $v = 1; $a = SplFixedArray::fromArray([&$v]); $v = 2; return $a[0]; });
show('getIterator', function () { $i = (new SplFixedArray(1))->getIterator(); $r = [get_class($i), $i->key(), $i->current(), $i->valid()]; $i->next(); $r[] = $i->valid(); $r[] = $i->key(); try { $i->current(); } catch (Exception $e) { $r[] = $e->getMessage(); } $i->rewind(); $r[] = $i->valid(); return $r; });
