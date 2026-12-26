<?php
// nApplyCount: what a sort callback may do to the storage being sorted, and
// that a clone made in the callback has a count of its own.
error_reporting(E_ALL & ~E_DEPRECATED);
foreach (['ArrayObject', 'ArrayIterator'] as $c) {
    foreach (['uasort', 'uksort'] as $sort) {
        $acts = [
            'construct' => fn($o) => $o->__construct([1]),
            'construct()' => fn($o) => $o->__construct(),
            'construct object' => fn($o) => $o->__construct(new ArrayObject([5])),
            'unserialize' => fn($o) => $o->__unserialize([0, [1], []]),
            'offsetSet' => fn($o) => $o[5] = 1,
        ];
        foreach ($acts as $name => $act) {
            $o = new $c([3, 1, 2]);
            $done = false;
            echo "$c $sort $name: ";
            try {
                $o->$sort(function ($a, $b) use ($o, $act, &$done) {
                    if (!$done) { $done = true; $act($o); }
                    return $a <=> $b;
                });
                echo 'ok';
            } catch (Error $e) {
                echo get_class($e), ': ', $e->getMessage();
            }
            $o['after'] = 1;
            echo ' ', json_encode($o->getArrayCopy()), "\n";
        }
        $o = new $c([3, 1, 2]);
        $keep = null;
        $o->$sort(function ($a, $b) use ($o, &$keep) { $keep ??= clone $o; return $a <=> $b; });
        $keep[] = 4;
        $keep->append(5);
        unset($keep[0]);
        $keep->uasort(fn($a, $b) => $a <=> $b);
        echo json_encode($keep->getArrayCopy()), "\n";
    }
}
class It extends ArrayIterator {}
$o = new ArrayObject([2, 1]);
try {
    $o->uasort(function ($a, $b) use ($o) { $o->__construct([1], 0, 'It'); return 0; });
} catch (Error $e) {
    echo $e->getMessage(), ' ', $o->getIteratorClass(), "\n";
}
spl_autoload_register(function ($c) { echo "<load $c>"; if ($c === 'Boom') { throw new Exception('boom'); } });
trait T {}
foreach (['Nope', 'Boom', 'T', 'It'] as $c) {
    try {
        $o = new ArrayObject;
        $o->__unserialize([0, [1], [], $c]);
        echo $o->getIteratorClass(), "\n";
    } catch (Exception $e) {
        echo get_class($e), ': ', $e->getMessage(), ' / ', $e->getPrevious()?->getMessage() ?? '-', "\n";
    }
}
