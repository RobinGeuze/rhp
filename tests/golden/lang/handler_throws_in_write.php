<?php
// The error handler throws on an undefined operand of a write: php finishes
// the instruction (null is stored, the operator computes with null), and an
// error of its own gets the handler's exception as the previous one.
set_error_handler(function ($n, $m) { throw new Exception($m); });
class P { public $n = 5; public ?int $t = 4; public int $i = 7; static $s = 3; }
#[AllowDynamicProperties] class Q {}
enum E { case A; }
class D { function __construct(public $n) {} function __destruct() { echo is_scalar($this->n) ? "D$this->n " : "D "; } }
$t = function (string $what, callable $f) {
    echo "$what: ";
    try { $r = $f(); echo "no exception"; }
    catch (Throwable $e) {
        echo get_class($e), " ", $e->getMessage();
        if ($p = $e->getPrevious()) echo " <- ", $p->getMessage();
    }
    echo "\n";
};
$o = new P; $a = ['k' => 1]; $l = 1; $name = 'n';
$t('prop', function () use ($o) { $o->n = $u; });
$t('typed', function () use ($o) { $o->t = $u; });
$t('int', function () use ($o) { $o->i = $u; });
$t('dynamic', function () use ($o) { $o->nn = $u; });
$t('created', function () use ($o) { $o->cr = 5; });
$t('refused', function () { E::A->x = 5; });
$t('name', function () use ($o, $name) { $o->n = 5; $o->$name = $u; });
$t('static', function () { P::$s = $u; });
$t('elem', function () use (&$a) { $a['k'] = $u; });
$t('new elem', function () use (&$a) { $a['z'] = $u; });
$t('append', function () use (&$a) { $a[] = $u; });
$t('var', function () use (&$l) { $l = $u; });
var_dump($o, $a, $l, P::$s);
$t('local', function () { try { $x = 1; $x = $u; } finally { var_dump($x); } });
$t('--', function () { try { $n--; } finally { var_dump($n); } });
$t('++', function () { try { $n++; } finally { var_dump($n); } });
$t('.=', function () { try { $k .= 'a'; } finally { var_dump($k); } });
$t('.= u', function () { try { $k = 'b'; $k .= $u; } finally { var_dump($k); } });
$t('-= u', function () { try { $k = 5; $k -= $u; } finally { var_dump($k); } });
$t('- u', function () { try { $k = 5; $k = $k - $u; } finally { var_dump($k); } });
$t('/= u', function () { try { $k = 5; $k /= $u; } finally { var_dump($k); } });
$t('"a" -= u', function () { try { $k = 'a'; $k -= $u; } finally { var_dump($k); } });
$t('both', function () { try { $k *= $u; } finally { var_dump($k); } });
$t('prop .=', function () use ($o) { $o->n = 'q'; $o->n .= $u; });
$t('elem +=', function () use (&$a) { $a['k'] = 3; $a['k'] += $u; });
var_dump($o->n, $a['k']);
$t('null->a', function () { $q = null; $q->a = $u; });
$t('const', function () { $c = 'Q'; $c::{$u}; });
$t('spread', function () { [...$u]; });
$t('obj[]', function () { $q = new Q; $q[$u]; });
$t('both read', function () { $k = 1; $k = $j - $u; });
$t('released', function () { $q = new D(3); $q->n = new D(4); $q->n = $u; });
$t('released 2', function () { $q = new D(5); $q->dyn = new D(6); });
