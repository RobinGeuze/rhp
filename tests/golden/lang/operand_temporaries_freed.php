<?php
// Temporaries as the operand of ::, clone, instanceof, a cast, a condition or
// echo are freed when that is done, not at the end of the statement.
class D { public $n; function __construct($n) { $this->n = $n; } function __destruct() { echo "[~{$this->n}]"; } static function st() { return 5; } function __clone() { $this->n .= 'c'; } const K = 7; public static $sp = 3; public $p = 4; function f() { return fn($x) => $x; } function g() { return $this->n; } function __get($n) { return 1; } function __isset($n) { return true; } function __toString() { return 's'; } function m() { return new D($this->n . 'm'); } function __invoke() { return 8; } }
function mk($n) { return new D($n); }
echo mk('a')::st(), "|a\n"; echo (clone mk('b'))->g(), "|b\n"; $x = [mk('c')::st(), print "in\n"];
echo mk('d')::K, "|d\n"; echo mk('e')::$sp, "|e\n"; echo mk('f')->p, "|f\n"; echo mk('g')->zz, "|g\n";
echo mk('h')(), "|h\n"; if (mk('i')::st() == 5) echo "in i\n"; echo mk('j')::class, "|j\n";
echo count([mk('l')]), "|l\n"; echo mk('m') instanceof D, "|m\n";
$c = clone mk('n'); echo "after n\n"; unset($c); echo isset(mk('o')->p), "|o\n"; echo [mk('q'), 'g'](), "|q\n"; echo (string)is_object(mk('r')), "|r\n";
$m = 'g'; echo mk('s')->$m(), "|s\n"; $s = 'st'; echo mk('t')::$s(), "|t\n"; echo mk('u')?->g(), "|u\n"; echo [new D('v')][0]->g(), "|v\n"; $f = mk('w')->g(...); echo "w\n"; unset($f); echo "\n";
foreach ([1] as $_) { echo mk('y')::st() + 1, "|y\n"; } echo mk('z')->g() . mk('z2')->g(), "|z\n"; echo match (mk('A')::st()) { 5 => 'five' }, "|A\n";
echo (array)mk('B') ? 'y' : 'n', "|B\n"; echo mk('C') ? 'y' : 'n', "|C\n"; echo mk('E') == mk('F') ? 'y' : 'n', "|E\n"; echo gettype(mk('G')), "|G\n";
echo (new class { static function s() { return 'anon'; } })::s(), "\n"; echo mk('ar')::st(print 'arg '), "|ar\n";
function id($x) { return 1; }
if (mk('if')) echo "body\n"; if (!mk('not')) {} else echo "else\n"; if (mk('and') && print "right ") echo "body\n"; if (mk('or') || 0) echo "body\n";
$i = 0; while (mk("w$i") && $i++ < 1) echo "loop\n"; echo "after while\n"; do { echo "do\n"; } while (mk('dw') && 0); for ($i = 0; mk('for') && $i < 1; $i++) echo "for body\n"; echo "\n";
if (mk('x') instanceof D) echo "inst\n"; if (mk('q') == null) {} else echo "eq\n"; if (is_object(mk('io'))) echo "io\n"; if (empty(mk('em')->zz)) echo "em\n"; if (isset(mk('is')->n)) echo "is\n";
switch (mk('sw')) { default: echo "sw\n"; } switch (true) { case mk('c1'): echo "case\n"; } echo match (true) { mk('m') instanceof D => 'arm' }, "\n";
$x = mk('t') ? 'a' : 'b'; echo "$x\n"; $x = mk('el') ?: 'b'; echo "el\n"; unset($x); $x = mk('nc') ?? 1; echo "nc\n"; unset($x); echo "\n"; $x = (bool)mk('cast'); echo "cast\n"; echo !mk('n1'), "n\n"; echo mk('and2') && 1, "and\n"; echo mk('xor') xor 1, "xor\n";
echo [mk('dim')][0]->n, "dim\n"; echo mk('cat') . 'x', "cat\n"; echo "i{$i}" . mk('int'), "int\n"; echo id(mk('arg')), "arg\n"; echo (mk('chain')->m())->n, "chain\n"; foreach ([mk('fe')] as $v) { echo "fe\n"; } unset($v); echo "\n"; if (mk('a1') and mk('a2')) echo "a12\n"; if (id(mk('l1')) && id(mk('l2'))) echo "l12\n"; echo mk('m1')->m() ? 'T' : 'F', "m1\n"; if (mk('nm')->m()) echo "nm\n"; if (@mk('si')) echo "si\n";
if (($y = mk('as'))) echo "as\n"; unset($y); echo "\n"; try { if (mk('th') && throw new Exception) {} } catch (Exception) { echo "caught\n"; } echo intdiv(4, 2) + (mk('pl') ? 1 : 2), "pl\n"; list($a) = [mk('li')]; echo "li\n"; unset($a); echo "end\n";
function g() { yield mk('y1'); echo "in g\n"; yield 2; } foreach (g() as $q) { unset($q); echo "it\n"; } echo gettype(mk('gt')), "\n"; print mk('pr') . "\n"; echo clone mk('cl'), "cl\n"; $r = (object)['a' => mk('o')]; echo "o\n"; unset($r); (function () { return mk('rt') ? 1 : 0; })(); echo "rt\n"; (mk('st')); echo "st\n"; mk('st2')->m()->m(); echo "st2\n";
