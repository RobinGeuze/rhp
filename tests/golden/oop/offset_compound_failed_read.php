<?php
// A compound assignment to an element whose read throws: "Cannot use object
// of type X as array", with the exception before it as the previous one.
class K {}
class AA implements ArrayAccess {
    function offsetGet($o): mixed { throw new LogicException('get'); }
    function offsetSet($o, $v): void { echo "set\n"; }
    function offsetExists($o): bool { return true; }
    function offsetUnset($o): void {}
}
$k = new K;
$ops = [
    '.=' => function ($m) use ($k) { $m[$k] .= 'x'; },
    '+=' => function ($m) use ($k) { $m[$k] += 1; },
    '++' => function ($m) use ($k) { $m[$k]++; },
    '??=' => function ($m) use ($k) { $m[$k] ??= 1; },
];
foreach ([WeakMap::class, AA::class, SplObjectStorage::class] as $cls) {
    foreach ($ops as $op => $f) {
        echo "$cls $op";
        try {
            $f(new $cls);
            echo ' ok';
        } catch (Throwable $e) {
            do {
                echo ' | ', $e::class, ': ', preg_replace('/#\d+/', '#N', $e->getMessage());
            } while ($e = $e->getPrevious());
        }
        echo "\n";
    }
}
try { get_object_vars('x'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
