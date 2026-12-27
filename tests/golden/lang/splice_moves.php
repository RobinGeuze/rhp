<?php
// array_splice() and array_unshift() of lists, whose elements move, and of
// what does not move.
class D { function __construct(public $n) {} function __destruct() { echo "~$this->n "; } }
function show($a) { echo json_encode($a), ' ', array_key_last($a) ?? '-', "\n"; }
$l = [1, 'two', 3.0, null, [5], true];
$copy = $l;
show(array_splice($l, 1, 2)); show($l);
array_splice($l, 0, 1, ['x' => 'a', 'b']); show($l);
array_splice($l, -1); show($l); array_splice($l, 2, -1, 'mid'); show($l);
array_splice($l, 99, 5, [new D(1), null]); array_splice($l, 0, 0, [[]]); show($l);
echo "drop "; array_splice($l, 1, 5); echo "after\n"; show($l); show($copy);
$l = [1, 2, 3]; $l[] = 4; array_splice($l, 0, 1); $l[] = 'next'; show($l);
array_splice($l, 0); $l[] = 'first'; show($l);
// Holes, string keys, references.
$h = [1, 2, 3, 4]; unset($h[1]); show(array_splice($h, 1, 1)); show($h);
$k = ['a' => 1, 5 => 2, 'b' => 3, 9 => 4]; show(array_splice($k, 1, 2, ['r', 's'])); show($k);
$x = 1; $r = [&$x, 2, 3]; array_splice($r, 1, 1); $x = 7; show($r); $kept = array_splice($r, 0, 1); $x = 8; show($kept);
$i = [1, 2, 3, 4, 5];
foreach ($i as $n => &$v) { if ($v == 2) array_splice($i, 0, 1, [10, 11, 12]); echo $n, '=', $v, ' '; if ($n > 8) break; }
unset($v); show($i);
// The pointer.
$p = [1, 2, 3]; next($p); array_splice($p, 1, 1); var_dump(current($p)); next($p); array_unshift($p, 'u', 'v'); var_dump(current($p));
show($p); $e = []; array_unshift($e, 1); array_unshift($e, [2], new D(2)); show($e); $e = null;
$u = ['s' => 1, 3 => 2]; echo array_unshift($u, 'z'), ' '; show($u);
$self = [1, 2]; array_unshift($self, $self); show($self); array_splice($self, 1, 1, $self); show($self);
