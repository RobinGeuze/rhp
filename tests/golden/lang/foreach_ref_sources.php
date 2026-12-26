<?php
// What a by-reference foreach writes to.
set_error_handler(function ($n, $m, $f, $l) { echo "$m @$l\n"; return true; });
class C {
    public $a = [1, 2];
    function &ref() { static $s = [1, 2]; return $s; }
    function &copy() { return clone $this; }
}
$a = [1, 2];
foreach (($a) as &$v) { $v++; }
unset($v);
echo json_encode($a), "\n";
$c = new C;
foreach (($c->a) as &$v) { $v++; }
unset($v);
echo json_encode($c), "\n";
foreach ($c->ref() as &$v) { $v++; }
unset($v);
echo json_encode($c->ref()), "\n";
foreach (array_map('strtoupper', ['a']) as &$v) { echo $v, "\n"; }
unset($v);
$r = &$c->copy();
var_dump($r == $c);
