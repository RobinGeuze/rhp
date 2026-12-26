<?php
// Writing a property below an uninitialized typed property: the fetch for
// writing gives null.
#[AllowDynamicProperties]
class C {
    public array $x;
    public ?C $o;
    public C $c;
    public readonly C $r;
    public private(set) C $p;
}
$t = [
    fn($c) => $c->x[0]->p = 1, fn($c) => $c->o->p = 1, fn($c) => $c->c->p = 1, fn($c) => $c->r->p = 1, fn($c) => $c->p->p = 1,
    function ($c) { $c->o->p[] = 1; }, function ($c) { $c->x[0]->p[] = 1; }, fn($c) => $c->o->p->q = 1,
    fn($c) => $c->x[0]->p->q = 1, fn($c) => $c->x['a']['b']->p = 1, function ($c) { $r = &$c->o->p; },
];
foreach ($t as $i => $f) {
    $c = new C;
    try { $f($c); echo "$i: ok\n"; } catch (Error $e) { echo "$i: ", $e->getMessage(), "\n"; }
}
