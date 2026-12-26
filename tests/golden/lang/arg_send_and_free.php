<?php
// By-reference arguments with names, after unpacks and in partial applications,
// and temporaries freed by the instruction that reads them.
set_error_handler(function ($n, $m) { echo "[$n $m]\n"; return true; });
class D { function __construct(public $n) {} function __destruct() { echo "~{$this->n}\n"; } const X = 1; static $s = 2; static function m(...$a) { echo "m\n"; return 1; }
  function __toString() { return "s{$this->n}"; } }
class T {
  function r(&$x, $y = 0) { $x = 'set'; }
  function v($x, $y = 0) { $x = 'no'; }
  static function sr(&$x, $y = 0) { $x = 'sset'; }
  function va($a = 0, &...$r) { foreach ($r as $k => $_) $r[$k] = "va$k"; }
  function __call($n, $a) { echo "$n "; var_dump($a); }
}
function fr(&$x, $y = 0) { $x = 'fset'; }
function fv($x, $y = 0) { return $x; }
function d($n) { return new D($n); }
function t() {
  $t = new T; $m = 'r'; $f = 'fr'; $sm = 'sr'; $c = 'T'; $cl = fr(...); $sort = 'sort';
  $a = ['k' => 1]; $o = new stdClass; $u = [0 => 5]; $n = 'zz';
  $t->r(x: $a['r1']); $t->$m(x: $a['r2']['d']); $c::sr(x: $a['r3']); T::$sm(x: $a['r4']); $f(x: $a['r5']); $cl(x: $a['r6']); $cl(x: $o->p); $t->r(x: $$n); 
  $s = ['q' => [3, 1, 2]]; $sort(array: $s['q']); $k = sort(...); $s['w'] = [9, 8]; $k(array: $s['w']);
  var_dump($a, $o, $zz, $s);
  // after an unpack
  $y = ['y' => 1]; $e = [];
  $t->r(...$e, x: $a['u1']); $f(...$e, x: $a['u2']); $cl(...$e, x: $o->q); $t->va(...[1], z: $a['va']); $t->va(z: $o->vz); $t->r(...$y, x: $undef1); $t->v(...$e, x: $a['none']);
  try { $t->r(...['x' => 1], x: $a['dup']); } catch (Error $e2) { echo $e2->getMessage(), "\n"; }
  var_dump($a, $o, $undef1);
  // undefined by value
  $t->v(x: $und2); $f = 'fv'; $f(x: $a['nokey']); $f(y: $a['nokey2'], x: $o->nop); $t->nomethod(x: $a['k'], z: $und3);
  var_dump(array_keys($a), get_object_vars($o) );
  // partial
  $p = $t->r(x: $a['p1'], y: ?); $p(1); $p = fr(x: $a['p2'], y: ?); $p(1); $fr = 'fr'; $p = $fr(x: $und4, y: ?); $p(2); $p = $fr($a['p5'], ?); $p(2); $p = T::sr(x: $o->pp, y: ?); $p(3);
  $p = $t->v(x: $a['pv'], y: ?); $p(1); $p = $fr($$n, ?); $p(1);
  var_dump($a, $o, $und4, $zz);
  $g = 5; $t->v(x: $g); debug_zval_dump($g);
  $t->r(x: $g, y: $g = 7); var_dump($g);
}
t();
echo "--- free\n";
echo d(1), "|\n"; print d(2); echo "after2\n";
var_dump(d(3) instanceof D); var_dump(d(4) instanceof (d(5)));
echo d(6)::X, "\n"; echo d(7)::$s, "\n"; d(8)::m(print("arg\n")); $q = clone d(9); echo "cl\n"; $q = null;
$x = (string)d(10); echo "$x\n"; $x = (array)d(11); echo "arr\n"; echo d(12)?->n, "\n";
switch (true) { case d(13)->n === 0: case d(14): echo "c14\n"; break; }
echo match (true) { d(15) => 1, default => d(16) }, "\n";
$w = true ? d(17) : 0; $w = null; echo d(18) ?? 1, "\n"; $x = @d(19); $x = null; echo "s\n";
echo (function () { return d(20); })(), "\n"; [new class { function __destruct() { echo "anon\n"; } }, 'x'] instanceof D; echo "end\n";
echo "fin\n";
