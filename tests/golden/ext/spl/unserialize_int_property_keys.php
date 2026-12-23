<?php
// Members of an unserialized SPL object are named by strings.
set_error_handler(function ($n, $m) { echo $m, "\n"; return true; });
class S extends SplObjectStorage {}
$o = new S;
$o->__unserialize([[], [7 => 'seven', 'x' => 1]]);
var_dump($o, $o->{'7'}, isset($o->{7}));
$l = new SplDoublyLinkedList;
$l->__unserialize([0, [1], [3 => 'three']]);
var_dump($l, $l->{'3'});
var_dump(clone $l == $l);
