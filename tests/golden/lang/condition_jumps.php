<?php
// Conditions of !, &&, ||, and, or, xor and isset() in every place that
// jumps on one: the order of the operands, what is skipped, and when a
// temporary goes.
set_error_handler(function ($no, $msg, $file, $line) { echo "[$msg on line $line]\n"; return true; });
class D {
    public $p;
    function __construct(public string $n) { echo "+$n "; }
    function __destruct() { echo "-{$this->n} "; }
    function yes() { return true; }
    function no() { return false; }
    function __isset($k) { echo "isset($k) "; return $k !== 'none'; }
    function __get($k) { echo "get($k) "; return $k === 'null' ? null : new D($k); }
}
function t($n) { echo "t$n "; return true; }
function f($n) { echo "f$n "; return false; }
function v($x) { echo "v "; return $x; }

for ($m = 0; $m < 8; $m++) {
    $x = $m & 1 ? 't' : 'f';
    $y = $m & 2 ? 't' : 'f';
    $z = $m & 4 ? 't' : 'f';
    echo $m, ': ';
    if ($x(1) && $y(2) && $z(3)) echo 'A ';
    if ($x(1) || $y(2) || $z(3)) echo 'B '; else echo 'b ';
    if ($x(1) && ($y(2) || $z(3))) echo 'C '; else echo 'c ';
    if (($x(1) && $y(2)) || $z(3)) echo 'D '; else echo 'd ';
    if (!($x(1) && !$y(2)) || !$z(3)) echo 'E '; elseif (!$y(4)) echo 'e1 '; else echo 'e2 ';
    if (!($x(1) || $y(2)) and !!$z(3)) echo 'F ';
    if ($x(1) xor $y(2)) echo 'G ';
    echo ($x(1) || !$y(2)) && $z(3) ? 'H ' : 'h ';
    var_dump($x(1) && !$y(2) || $z(3));
    var_dump(!($x(1) && $y(2) && $z(3)), $x(1) ?: $y(2));
}

echo "constants: ";
if (true && t(1)) echo 'a ';
if (false && t(1)) echo 'b ';
if (t(1) && false) echo 'c ';
if (true || t(1)) echo 'd ';
if (!(false || f(1))) echo 'e ';
if (!0 && !'' && ![]) echo 'f ';
if (1 && (t(1) || true) && !false) echo 'g ';

echo "\ntemporaries: ";
if (new D('a') && !(new D('b'))) echo 'no '; else echo 'else ';
if ((new D('c'))->yes() && !(new D('d'))->no()) echo 'then ';
if ((new D('e'))->no() || [new D('f')]) echo 'then ';
echo !new D('g') || (new D('h'))->p ? 'yes ' : 'no ';
while (!(new D('i'))) echo 'never ';
do { echo 'once '; } while (!(new D('j')) || (new D('k'))->no());

echo "\nisset: ";
$a = ['x' => 1, 'n' => null, 'o' => new D('o'), 's' => 'str'];
$u = null;
if (isset($a)) echo '1 ';
if (!isset($u)) echo '2 ';
if (isset($a, $a['x'], $a['o']->q)) echo '3 ';
if (!isset($a, $a['n'], $a['o']->q)) echo '4 ';
if (isset($a['o']->none) || isset($a['s'][1], $a['s'][-1])) echo '5 ';
if (isset($a['s'][3]) || !isset($a['s']['x'])) echo '6 ';
if (isset($a['o']->q->r) && !isset($a['o']->null->r)) echo '7 ';
if (isset($nope?->x) || isset($a['o']?->z)) echo '8 ';
if (!isset($a[v('x')], $a[v('n')], $a[v('s')])) echo '9 ';
var_dump(isset($a['x']), isset($a['n']), isset($a['x'], $a['n']), isset($a['o']->none), !isset($a['q']));
$r = isset($a['x']) && isset($a['s']) ? isset($a['q']) : 5;
var_dump($r);

echo "loops: ";
$i = 0;
while ($i < 5 && !isset($a[$i])) { if ($i == 3) { $a[4] = 1; } echo $i++, ' '; }
for ($i = 0, $j = 9; $i < 9 && $j > 5 || $i < 2; $i++, $j--) { if ($i == 1) continue; echo "$i$j "; }
for ($i = 0; t($i), $i < 2 && t('x'); $i++);
$i = 0;
while (true && $i < 10) { if ($i++ < 3 || $i > 6) continue; if ($i == 6) break; echo $i, ' '; }
do { echo $i, ' '; } while (++$i < 8 && !isset($a['z']) || $i == 8);
while (!isset($q) || !isset($q[2])) $q[] = 1;
echo count($q), "\n";

function warn($o) {
    if (!$undef1
        && ($undef2
            || !$undef3)) {
        echo "in\n";
    }
    if (isset($undef4) || $o['a']['b'] || !$o->c) {
        echo "in\n";
    }
    try {
        if (t(1) && isset($o[new stdClass])) echo "?";
    } catch (TypeError $e) { echo get_class($e), $e->getLine(), "\n"; }
    try {
        while (t(1)
            && !(1 % 0)) echo "?";
    } catch (Error $e) { echo $e->getMessage(), $e->getLine(), "\n"; }
}
warn([]);
warn(null);
if (!NAN && t(1) || f(2)) echo "?";
$nan = NAN;
if (!$nan || !($nan && f(3))) echo "nan\n";
echo "end ";
