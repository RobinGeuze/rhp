<?php
// exit while the arguments of a constructor run: the object made for it is
// not destructed, the others are.
class D { function __construct(public $n) {} function __destruct() { echo "dtor $this->n\n"; } }
function leave() { $l = new D('local'); exit("bye\n"); }
$a = new D('first');
$b = new D(new D(array_map(fn($x) => new D(leave()), [1])));
