<?php
// An exception between arguments: those sent go with the call, what was just
// computed and the operands of a frameless call are temporaries.
class D { public $p; function __construct(public $n) {} function __destruct() { echo "~$this->n\n"; } function m(...$a) { return $a[0]; } function __clone() { $this->n .= 'c'; } }
class T extends D { function __destruct() { parent::__destruct(); throw new Exception($this->n); } }
function f(...$a) {}
function thr() { throw new Exception('thr'); }
$cases = [
    function () { $l = new D('l'); (new D('this'))->m(...)(clone new T('t')); },
    function () { $l = new D('l'); f(new D('sent'), (new T('t'))->m(new D('result'))); },
    function () { $l = new D('l'); (new D('this'))->m(new D('sent'), (new T('t'))->m(new D('result'))); },
    function () { $l = new D('l'); f(new D('a'), new D('b'), thr()); },
    function () { $l = new D('l'); (new D('this'))->m(new D('a'), f(new D('b'), thr())); },
    function () { $l = new D('l'); $x = max(new D('a'), thr()); },
    function () { $l = new D('l'); foreach ([new D('array')] as $v) { $x = max(new D('a'), thr()); } },
];
foreach ($cases as $i => $case) {
    echo "- $i\n";
    try { $case(); } catch (Exception $e) { echo $e->getMessage(), "\n"; unset($e); }
}
