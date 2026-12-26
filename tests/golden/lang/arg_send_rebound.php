<?php
// php binds a by-reference argument, and copies a by-value one, when it is
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
// sent: a later argument that rebinds the variable does not change it.
use function extract as spill;
class A
{
    function v($a, $b = 2) { echo json_encode([$a, $b]), "\n"; }
    function r(&$x, $y = 0) { $x = 'set'; }
    function two(&$x, &$y) { $x = 1; $y = 2; }
}
function assign_ref() { $o = new A; $x = 1; $y = 2; $o->r($x, $x = &$y); echo "assign_ref: ", json_encode([$x, $y]), "\n"; }
function assign_ref_value() { $o = new A; $x = 1; $y = 2; $o->v($x, $x = &$y); }
function assign_ref_dyn() { $o = new A; $x = 1; $y = 2; $n = 'x'; $o->r($x, $$n = &$y); echo "assign_ref_dyn: ", json_encode([$x, $y]), "\n"; }
function assign_ref_nested() { $o = new A; $x = 1; $y = 2; $o->r($x, [1, [$x = &$y]]); echo "assign_ref_nested: ", json_encode([$x, $y]), "\n"; }
function list_ref() { $o = new A; $x = 1; $y = [2]; $o->r($x, [&$x] = $y); echo "list_ref: ", json_encode([$x, $y]), "\n"; }
function assign() { $o = new A; $x = 1; $o->v($x, $x = 5); $o->r($x, $x = 6); var_dump($x); }
function undef_then_set() { $o = new A; $o->r($x, $x = 5); var_dump($x); }
function printed() { $o = new A; $o->v($u, print("printed\n")); }
function extracted() { $o = new A; $x = 1; $o->r($x, extract(['x' => &$GLOBALS['g']], EXTR_REFS)); echo "extract: "; var_dump($x, $GLOBALS['g'] ?? null); }
function spilled() { $o = new A; $x = 1; $h = 7; $o->r($x, spill(['x' => &$h], EXTR_REFS)); echo "spill: "; var_dump($x, $h); }
function by_closure() { $o = new A; $x = 1; $g = function () use (&$x) { $x = 9; return 3; }; $o->v($x, $g()); $o->r($x, $g()); var_dump($x); }
function twice() { $o = new A; $x = 1; $o->two($x, $x); var_dump($x); }
function evaled() { $o = new A; $x = 1; $o->r($x, eval('unset($x); return 1;')); echo "eval: "; var_dump(isset($x)); }
function included() { $o = new A; $x = 1; $y = 2; $o->r($x, include __DIR__ . '/arg_send_rebound.inc'); echo "include: "; var_dump($x, $y); }
function included_value() { $o = new A; $x = 1; $y = 2; $o->v($x, include __DIR__ . '/arg_send_rebound.inc'); var_dump($x); }
function element() { $o = new A; $x = [1]; $o->r($x[0]); $z = $x; $o->v($z); var_dump($x); }
function nested() { $o = new A; $x = 1; $o->v($x, $o->r($x)); $x = 1; $o->r($x, $o->v($x)); var_dump($x); }
function forget() { unset($GLOBALS['w']); return 1; }
function change() { $GLOBALS['w'] = 'changed'; return 1; }
assign_ref(); assign_ref_value(); assign_ref_dyn(); assign_ref_nested(); list_ref(); assign(); undef_then_set(); printed();
extracted(); spilled(); by_closure(); twice(); evaled(); included(); included_value(); element(); nested();
// Global variables: any function can rebind or change them.
$o = new A;
$w = 1; $o->r($w, forget()); echo "forget: "; var_dump(isset($w));
$w = 1; $o->v($w, forget()); var_dump(isset($w));
$w = 1; $o->v($w, change()); var_dump($w);
$w = 1; $o->r($w, change()); var_dump($w);
