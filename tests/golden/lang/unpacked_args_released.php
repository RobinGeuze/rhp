<?php
// Unpacked and named arguments go with the call that got them.
class D
{
    public function __construct(public $n) {}
    public function __destruct() { echo "~{$this->n} "; }
}
class N {}
class K { public function __construct(...$a) { echo 'ctor '; } }
class S
{
    public function __construct($a = null) {}
    public function m($a) { return 1; }
    public static function s($a) { return 1; }
    public function __call($n, $a) { return 1; }
}
function f($x) { return 1; }
function r(&$x, $y = 1) { return 1; }
function list_of($n) { return [new D($n)]; }
$o = new S;
$c = 'is_object';
$cl = function ($x) { return 1; };
$a = [new N(...[new D('N')]), print("next\n")];
$a = [new K(...[new D('K')]), print("next\n")];
$a = [new S(...[new D('S')]), print("next\n")];
$a = [f(...[new D('f')]), print("next\n")];
$a = [f(...list_of('f()')), print("next\n")];
$a = [f(x: new D('named')), print("next\n")];
$a = [$o->m(...[new D('m')]), print("next\n")];
$a = [$o->m(...list_of('m()')), print("next\n")];
$a = [$o->undefined(...[new D('__call')]), print("next\n")];
$a = [S::s(...[new D('s')]), print("next\n")];
$a = [S::s(...list_of('s()')), print("next\n")];
$a = [$cl(...[new D('closure')]), print("next\n")];
$a = [$cl(...list_of('closure()')), print("next\n")];
$a = [is_object(...[new D('builtin')]), print("next\n")];
$a = [$c(...[new D('dynamic')]), print("next\n")];
$a = [$c(value: new D('dynamic, named')), print("next\n")];
$a = [f(...(function () { yield new D('generator'); })()), print("next\n")];
$a = [r(...list_of('by reference')), print("next\n")];

enum Suit: string { case A = 'a'; }
$m = 'Suit::from';
var_dump($m('a'));
$m = 'Suit::cases';
echo count($m()), "\n";
echo "end\n";
