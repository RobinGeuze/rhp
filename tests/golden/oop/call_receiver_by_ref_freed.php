<?php
// The receiver of a call that a function returned by reference goes with the
// call, also from a site that has run before.
class P {
    public function __construct(public $v = 0) {}
    public function weak() { return WeakReference::create($this); }
    public function add(int $n) { return $this->v + $n; }
    public function many(...$n) { return WeakReference::create($this); }
}
function &make($i) { $o = new P($i); $r = &$o; return $r; }
for ($i = 0; $i < 3; $i++) {
    $w = make($i)->weak();
    var_dump($w->get());
    $w = make($i)->many($i);
    var_dump($w->get());
    echo make($i)->add(1), ' ', make($i)->add('2'), ' ', spl_object_id(new P), "\n";
}
