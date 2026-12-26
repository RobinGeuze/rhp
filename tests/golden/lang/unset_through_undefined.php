<?php
// unset() below an undefined variable, property or element.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
function f(){ unset($q->a->k); unset($q[1]->k); unset($q->a[1]); unset($q[1][2]); unset($q->a); unset($q[1]); unset($$z[1]); unset($$z->k); }
f();
$o = new stdClass; unset($o->x->y); unset($o->x[1]); unset($o->x->y->z); $a=[]; unset($a['x']->y); unset($a['x']['y']->z); var_dump($o,$a);
