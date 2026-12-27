<?php
// An internal class lists its parent's constants before its own, a user
// class its own first; what an SPL iterator can be called or counted for.
class U extends RecursiveArrayIterator { const A = 1; }
foreach (['RecursiveArrayIterator', 'RecursiveTreeIterator', 'FilesystemIterator', 'GlobIterator', 'U'] as $c) {
    echo $c, ': ', implode(' ', array_keys((new ReflectionClass($c))->getConstants())), "\n";
}
$c = new CachingIterator(new ArrayIterator([1]));
var_dump(is_callable([$c, 'none']), is_callable([$c, 'getArrayCopy']), method_exists($c, '__call'));
foreach ([new RecursiveIteratorIterator(new RecursiveArrayIterator([1])), new IteratorIterator(new ArrayIterator([1]))] as $o) {
    try { var_dump(count($o)); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
}
