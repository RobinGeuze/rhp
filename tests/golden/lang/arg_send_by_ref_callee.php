<?php
// By-reference parameters of callees known only at run time, by every kind of
// call: the callee's reference and the caller's variable are one.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function f(&$a, $b = null) { $a = "f$b"; }
class A
{
    public $kept;
    function r(&$a, $b = null) { $a = "r$b"; }
    function keep(&$a) { $this->kept = &$a; }
    function gen(&$a) { $a = 'gen'; yield 1; $a = 'gen2'; }
    function va(&...$a) { foreach ($a as $k => &$x) $x = "va$k"; }
    static function s(&$a) { $a = 's'; }
    function __invoke(&$a) { $a = 'invoke'; }
    function __construct(&$a = null) { $a = 'new'; }
}
class B extends A { function r(&$a, $b = null) { parent::r($a, $b); $a .= '+'; } }
class M { function __call($n, $a) { $a[0] = 'changed'; } static function __callStatic($n, $a) { $a[0] = 'changed'; } }
function local()
{
    $o = new A; $out = [];
    $x = 1; $o->r($x, 2); $out[] = $x;
    $x = 1; (new B)->r($x, 2); $out[] = $x;
    $x = 1; A::s($x); $out[] = $x;
    $m = 'r'; $x = 1; $o->$m($x); $out[] = $x;
    $m = 's'; $x = 1; A::$m($x); $out[] = $x;
    $c = 'A'; $x = 1; $c::s($x); $out[] = $x;
    $x = 1; new A($x); $out[] = $x;
    $x = 1; new $c($x); $out[] = $x;
    $x = 1; $o($x); $out[] = $x;
    $f = 'f'; $x = 1; $f($x, 3); $out[] = $x;
    $f = 'A::s'; $x = 1; $f($x); $out[] = $x;
    $f = [$o, 'r']; $x = 1; $f($x); $out[] = $x;
    $f = f(...); $x = 1; $f($x); $out[] = $x;
    $f = $o->r(...); $x = 1; $f($x); $out[] = $x;
    $f->__invoke($x, 7); $out[] = $x;
    $f = fn (&$q) => $q = 'fn'; $x = 1; $f($x); $out[] = $x;
    $x = 1; $f->__invoke($x); $out[] = $x;
    $x = 1; [$f, '__invoke']($x); $out[] = $x;
    $f = 'sort'; $x = [2, 1]; $f($x); $out[] = $x;
    $f = sort(...); $x = [2, 1]; $f($x); $out[] = $x;
    $x = [2, 1]; $f->__invoke($x); $out[] = $x;
    $x = [2, 1]; [$f, '__invoke']($x); $out[] = $x;
    $f = 'array_multisort'; $x = [2, 1]; $y = [3, 4]; $f($x, $y); $out[] = [$x, $y];
    $f = 'preg_match'; $f('/b/', 'abc', $x); $out[] = $x;
    $f = 'str_replace'; $f('a', 'b', 'aa', $x); $out[] = $x;
    $x = 1; $y = 2; $o->va($x, $y, $z); $out[] = [$x, $y, $z];
    $x = 1; $g = $o->gen($x); $out[] = $x; $g->current(); $out[] = $x; $g->next(); $out[] = $x;
    $x = 1; (new M)->foo($x); M::bar($x); $out[] = $x;
    $x = 1; $o->r(($x)); $out[] = $x;
    $f = 'f'; $x = 1; $f((($x))); $out[] = $x;
    $o->r(($new), 5); $out[] = $new;
    $x = 1; $o->r(b: 6, a: ($x)); $out[] = $x;
    $x = 1; $o->r(($x), ...[7]); $out[] = $x;
    $x = 1; later(($x)); $out[] = $x;
    foreach ($out as $v) echo json_encode($v), "\n";
}
function later(&$a) { $a = 'later'; }
local();
// The reference lasts as long as the callee keeps it; a copy sent before does not.
function kept() { $o = new A; $x = 1; $copy = $x; $o->keep($x); $o->kept = 2; $y = $x; $o->kept = 3; var_dump($copy, $x, $y); $x = 4; var_dump($o->kept); }
kept();
function recursed($n, &$acc) { $o = new class { function add(&$a, $n) { $a[] = $n; if ($n) $this->add($a, $n - 1); } }; $o->add($acc, $n); }
recursed(3, $acc); echo json_encode($acc), "\n";
// Values that are no variables.
function v() { return 1; }
$o = new A;
$o->r(v());
try { $o->r(1); } catch (Error $e) { echo $e->getMessage(), "\n"; }
$f = 'sort';
try { $f([1]); } catch (Error $e) { echo $e->getMessage(), "\n"; }
// Global variables, seen by name.
function show() { echo json_encode([$GLOBALS['gl'] ?? null, $GLOBALS['gu'] ?? null]), "\n"; }
$gl = 1; $o->r($gl); $o->r($gu); show();
$copy = $GLOBALS; $o->r($gl, 9); echo json_encode([$copy['gl'], $gl]), "\n";
