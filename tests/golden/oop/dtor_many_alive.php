<?php
// With hundreds or thousands of destructible objects alive the VM looks for
// released ones less often: one still goes soon after its release, not at
// the end of the script.
class D
{
    public function __construct(public $n) {}
    public function __destruct() { if ($GLOBALS['show']) { echo "~$this->n "; } }
}
class Reg
{
    public $items = [];
    public $cache = [];
    public $one;
    public function drop($k) { unset($this->items[$k]); }
}
function f($x) { return $x; }
$show = true;
foreach ([[300, 5000], [1000, 1500], [5000, 500]] as [$n, $writes]) {
    $r = new Reg;
    for ($i = 0; $i < $n; $i++) { $r->items[$i] = new D($i); }
    for ($i = 0; $i < $writes; $i++) { $r->cache['k'] = [$i]; }
    // Loops without a call, with a builtin, with a function.
    unset($r->items[7]);
    for ($i = 0; $i < 1000; $i++) { $x = $i + 1; }
    echo "a ";
    $r->items[8] = null;
    for ($i = 0; $i < 1000; $i++) { strlen("x"); }
    echo "b ";
    $r->drop(9);
    for ($i = 0; $i < 1000; $i++) { f($i); }
    echo "c ";
    // Where the VM sees what it drops, at once.
    $d = new D('var'); $d = null; echo "d ";
    $r->one = new D('prop'); $r->one = null; echo "e ";
    f(new D('arg')); echo "f\n";
    $show = false;
    $r = null;
    $show = true;
}
