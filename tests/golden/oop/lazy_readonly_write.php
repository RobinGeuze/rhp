<?php
// A write to a readonly property with a default (a constructor-promoted or
// redeclared one) of a lazy object is refused before it is initialized.
class L { public readonly int $a = 1; public private(set) int $b = 2; public $c = 3; }
$r = new ReflectionClass('L');
$new = [
    'ghost' => fn() => $r->newLazyGhost(function ($o) { echo "init "; }),
    'proxy' => fn() => $r->newLazyProxy(function ($o) { echo "init "; return new L; }),
    'reset' => function () use ($r) {
        $p = new L; $r->resetAsLazyGhost($p, function ($o) { echo "init "; }); return $p;
    },
];
$do = [
    '=' => function ($p) { $p->a = 9; },
    '= b' => function ($p) { $p->b = 9; },
    '++' => function ($p) { $p->a++; },
    '.=' => function ($p) { $p->a .= 1; },
    '[]' => function ($p) { $p->a[] = 1; },
    '&' => function ($p) { $q = &$p->a; },
    'unset' => function ($p) { unset($p->a); },
    '= c' => function ($p) { $p->c = 9; },
];
foreach ($new as $k => $make) {
    foreach ($do as $op => $f) {
        $p = $make();
        echo "$k $op: ";
        try { $f($p); echo "ok"; } catch (Error $e) { echo $e->getMessage(); }
        echo " ", $r->isUninitializedLazyObject($p) ? "lazy" : "initialized", "\n";
    }
}
