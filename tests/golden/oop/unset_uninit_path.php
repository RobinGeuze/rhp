<?php
// unset() along a path through an uninitialized typed property.
ob_start(fn($out) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $out));
class D { public $prop=1; public D $z; public $u=[1]; }
class C { public D $x; static D $y; public ?D $n; public array $a; static array $sa; }
$c = new C;
$t=[
 fn()=>(function() use($c){ unset($c->x[0]->prop); })(),
 fn()=>(function() use($c){ unset($c->x->prop); })(),
 fn()=>(function() use($c){ unset($c->x->z->prop); })(),
 fn()=>(function() use($c){ unset($c->x->u[1]); })(),
 fn()=>(function() use($c){ unset($c->x[0]); })(),
 fn()=>(function() use($c){ unset($c->a[0]); })(),
 fn()=>(function() use($c){ unset($c->a[0][1]); })(),
 fn()=>(function() use($c){ unset($c->a[0]->q[1]); })(),
 fn()=>(function() use($c){ unset($c->und[0]->q); })(),
 fn()=>(function() use($c){ unset($c->und->q); })(),
 fn()=>(function() use($c){ unset($c->und->q->r); })(),
 fn()=>(function() use($c){ unset($c->und[1]); })(),
 fn()=>(function() use($c){ unset($q->und[1]); })(),
 fn()=>(function() use($c){ $q=[]; unset($q[1]->k); })(),
 fn()=>(function() use($c){ $q=[]; unset($q[1][2]->k); })(),
 function() { unset(C::$y[0]->prop); },
 function() { unset(C::$y->prop); },
 function() { unset(C::$y->z->prop); },
 function() { unset(C::$y[0]); },
 function() { unset(C::$sa[0]); },
 function() { unset(C::$sa[0][1]); },
 function() { unset(C::$sa[0]->x[1]); },
 function() { $n='y'; unset(C::$$n[0]); unset(C::$$n->prop);},
];
class E { public $u; }
#[AllowDynamicProperties]
class Dyn { public $u; public $o; }
readonly class Ro { }
$t[]=function() { $e=new E; unset($e->no[1]); var_dump($e); };
$t[]=function() { $e=new Dyn; $e->o=[new Dyn]; unset($e->no[1][2], $e->u[1], $e->o[0]->q[1], $e->o[5]->q[1]); var_dump($e); };
$t[]=function() { $e=new Ro; unset($e->no[1]); };
foreach($t as $i=>$f) { echo "$i: "; try { $f(); echo "ok\n"; } catch (Error $e) { echo $e->getMessage(), "\n"; } }
var_dump($c);
