<?php
// The iterators read an ArrayIterator's flags themselves: iterating a
// RecursiveIteratorIterator calls no deprecated method, nor an overriding
// getFlags().
set_error_handler(function ($no, $msg) { echo "[$no] $msg\n"; return true; });
class It extends RecursiveArrayIterator {
    public function getFlags(): int { echo "getFlags\n"; return self::CHILD_ARRAYS_ONLY; }
}
$data = [1, 'k' => [2, [3]], 'o' => (object) ['p' => 4]];
foreach ([RecursiveArrayIterator::class, It::class] as $c) {
    foreach ([0, RecursiveArrayIterator::CHILD_ARRAYS_ONLY] as $f) {
        echo "$c $f\n";
        foreach (new RecursiveIteratorIterator(new $c($data, $f)) as $k => $v) {
            echo $k, ' => ', is_object($v) ? get_class($v) : $v, "\n";
        }
    }
}
echo "deprecated\n";
$it = new ArrayIterator([3, 1, 2]);
$it->setFlags(ArrayIterator::ARRAY_AS_PROPS);
var_dump($it->getFlags());
$it->asort(); $it->ksort();
$it->uasort(fn($a, $b) => $b <=> $a);
$it->uksort(fn($a, $b) => $a <=> $b);
$it->natsort(); $it->natcasesort();
$it->unserialize($it->serialize());
print_r($it->getArrayCopy());
echo "ArrayObject\n";
$o = new ArrayObject([3, 1, 2]);
$o->setFlags($o->getFlags()); $o->asort(); $o->uasort(fn($a, $b) => 0); $o->unserialize($o->serialize());
$n = 0;
$o->uasort(function ($a, $b) use ($o, &$n) {
    if ($n++) { return 0; }
    foreach ([fn() => $o[] = 1, fn() => $o->offsetUnset(0), fn() => $o->exchangeArray([]), fn() => $o->unserialize('x')] as $f) {
        try { $f(); } catch (Error $e) { echo $e->getMessage(), "\n"; }
    }
    return 0;
});
var_dump((new ReflectionMethod('ArrayIterator', 'asort'))->isDeprecated(), (new ReflectionMethod('ArrayObject', 'asort'))->isDeprecated());
