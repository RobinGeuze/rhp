<?php
// A value refused by a by-reference parameter goes before the arguments sent earlier.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D { function __construct(public $n) {} function __destruct() { echo "d{$this->n} "; } }
function d($n) { return new D($n); }
class M { function m($a, &$b = 0) {} static function s($a, &$b = 0) {} }
$o = new M; $u = 'u'; function u($a, &$b = 0) {}
foreach ([
    fn () => M::s(d(1), new D(2)),
    fn () => $o->m(d(3), new D(4)),
    fn () => $u(d(5), new D(6)),
    fn () => $u(a: d(7), b: new D(8)),
    fn () => $o->m(a: d(9), b: new D(10)),
    fn () => new class(d(11), new D(12)) { function __construct($a, &$b) {} },
] as $f) {
    try { $f(); } catch (Error $e) { echo preg_replace("/\0.*(?=::)/", "", $e->getMessage()), "\n"; }
}
