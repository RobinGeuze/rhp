<?php
// Keys of CachingIterator given as null, and what count() makes of an
// object's answer.
set_error_handler(function ($n, $m) { echo "$n $m\n"; return true; });
$c = new CachingIterator(new ArrayIterator([1]), CachingIterator::FULL_CACHE);
$c[null] = 1;
var_dump(isset($c[null]), $c[null]);
unset($c[null]);
class K implements Countable { #[ReturnTypeWillChange] function count() { return new K; } }
var_dump(count(new K));
