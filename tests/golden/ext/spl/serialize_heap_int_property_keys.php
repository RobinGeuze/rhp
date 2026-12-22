<?php
// The heaps serialize their raw property table: "7" stays a string.
foreach ([new SplMinHeap, new SplPriorityQueue] as $h) {
    @$h->{'7'} = 8;
    echo $s = serialize($h), "\n";
    var_dump($h->__serialize()[0], @unserialize($s) == $h);
}
