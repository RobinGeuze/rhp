<?php
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
// `$$name` as an argument: by reference where the parameter is, also when the
// callee is known only at run time.
class A {
    function m(&$a) { $a = 1; }
    function w($a) { var_dump($a); }
    static function s(&$a) { $a = 3; }
    function __invoke(&$a) { $a = 4; }
}
function known(&$a) { $a = 'known'; }
function f(A $o) {
    $n = 'l1';
    $o->m($$n);
    var_dump($l1);
    $o->m(${'l2'});
    var_dump($l2);
    $o->w($$n);
    A::s($$n);
    var_dump($l1);
    $m = 'm';
    $o->$m(${'l3'});
    $o(${'l4'});
    known(${'l5'});
    later(${'l6'}, ${'l7'}['x']);
    $o->m(($$n));
    var_dump($l1, $l3, $l4, $l5, $l6, $l7);
    $list = [3, 1, 2];
    $n = 'list';
    sort($$n);
    preg_match('/b/', 'abc', ${'found'});
    echo json_encode([$list, $found]), "\n";
    $o->w(${'nope'});
}
if (true) {
    function later(&$a, &$b) { $a = 'later'; $b = 'too'; }
}
f(new A);
$n = 'g1';
(new A)->m($$n);
var_dump($g1);
