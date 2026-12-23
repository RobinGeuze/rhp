<?php
// A closure holds its bound object and what it captured: letting the closure
// go releases them there, wherever it was kept.
class D
{
    public function __construct(public string $n) {}
    public function __destruct() { echo "[$this->n]"; }
    public function me(...$x) { return $this; }
    public function fn() { return fn() => $this->n; }
}
class P { public $p; public static $s; }
function line(string $s) { echo " $s\n"; }
function by_ref(&$x) { $x = 1; }
function keep($x) { echo 'kept'; }

function cases(string $title): void
{
    echo "== $title\n";
    $o = new D('receiver'); $f = $o->me(...); $o = null; line('held'); $f = 1; line('overwritten');
    $f = (new D('null'))->me(...); $f = null; line('null');
    $f = (new D('unset'))->me(...); unset($f); line('unset');
    $f = (new D('fn'))->fn(); echo $f(); $f = 'x'; line('arrow function');
    $f = Closure::fromCallable([new D('callable'), 'me']); $f = 2; line('fromCallable');
    $d = new D('captured'); $f = function () use ($d) {}; $d = 1; $f = 1; line('captured');
    $d = new D('captured by reference'); $f = function () use (&$d) {}; unset($d); $f = 1; line('captured by reference');
    $f = (new D('one of two'))->me(...); $g = $f; $f = 1; line('a copy left'); $g = 1; line('both');
    $f = (new D('replaced'))->me(...); $f = (new D('by another'))->me(...); line('by a closure'); $f = 0; line('gone');
    $f = (new D('through ref'))->me(...); $r = &$f; $r = 1; line('through a reference'); unset($r);
    $f = (new D('by ref'))->me(...); by_ref($f); line('by-reference argument');
    keep((new D('argument'))->me(...)); line('argument');
    (new D('unused'))->me(...); line('unused');
    $a = [(new D('array'))->me(...)]; $a = 1; line('in an array');
    $o = new P; $o->p = (new D('property'))->me(...); $o->p = 1; line('property');
    P::$s = (new D('static'))->me(...); P::$s = 1; line('static property');
    static $st; $st = (new D('static variable'))->me(...); $st = 1; line('static variable');
    foreach ([(new D('loop'))->me(...)] as $f) { } $f = 1; line('loop variable');
    // By name: no compiled slot.
    $n = 'dynamic';
    $$n = (new D('dynamic'))->me(...); $$n = 1; line('by name');
    $$n = (new D('dynamic unset'))->me(...); unset($$n); line('unset by name');
    $$n = (new D('dynamic alias'))->me(...); $r = &$$n; unset($$n); line('alias left'); $r = 1; line('alias written'); unset($r);
    // Builtins that write variables.
    $v = (new D('extract'))->me(...); extract(['v' => 1]); line("extract $v");
    $x = 2; $v = (new D('extract refs'))->me(...); extract(['v' => &$x], EXTR_REFS); line("extract by reference $v"); unset($v);
    $$n = (new D('extract dynamic'))->me(...); extract([$n => &$x], EXTR_REFS); line('extract by reference, by name');
    $f = (new D('settype'))->me(...); settype($f, 'null'); line('settype');
}

cases('none alive');
$one = new D('one');
cases('one alive');
$f = (new D('global'))->me(...); $f = 1; line('global scope');
$f = (new D('global unset'))->me(...); unset($f); line('global unset');
$f = (new D('GLOBALS'))->me(...); $GLOBALS['f'] = 1; line('$GLOBALS');
$f = (new D('GLOBALS unset'))->me(...); unset($GLOBALS['f']); line('$GLOBALS unset');
$n = 'f'; $f = (new D('bound over'))->me(...); $x = 3; extract(['f' => &$x], EXTR_REFS); line('extract in the global scope');
echo "end\n";
