<?php
// Arguments that are no variable, sent by position or name to a by-reference
// parameter of a function known only at run time.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
function g($n){echo "g$n\n"; return $n;}
function u(&$a,$b=null){ $a++; echo "u\n";}
class M{ function m(&$a,$b=null){echo "m\n";} static function s(&$a,$b=null){echo "s\n";} function __invoke(&$a,$b=null){echo "inv\n";}}
$u='u'; $o=new M; $m='m';
foreach([
 fn()=>$u(b: g(2), a: 1), fn()=>$u(b: g(2), a: g(1)), fn()=>$u(g(1),g(2)), fn()=>$u(1,g(2)), fn()=>$u(a:1,b:g(2)),
 fn()=>$o->$m(b:g(2),a:1), fn()=>$o->m(b:g(2),a:1), fn()=>$o->m(1,g(2)), fn()=>$o->m(g(1),g(2)), fn()=>$o->m(b:g(2),a:g(1)),
 fn()=>M::s(b:g(2),a:1), fn()=>M::$m(b:g(2),a:1), fn()=>$o(b:g(2),a:1), fn()=>$o(b:g(2),a:g(1)), fn()=>[$o,'m'](b:g(2),a:1),
 fn()=>[$o,'m'](1,g(2)), fn()=>'M::s'(1,g(2)), fn()=>'M::s'(b:g(2),a:g(1)), fn()=>u(b:g(2),a:1), fn()=>u(b:g(2),a:g(1)),
 fn()=>$u(b:g(2),a:$zz[g(5)]), fn()=>$u(c:g(2),a:1), fn()=>$u(g(1),a:g(2)),
 fn()=>'sort'(g(1)), fn()=>'sort'(array:[1]), fn()=>('sort')(flags:g(1),array:[1]),fn()=>('preg_match')('/a/','a',g(1)),fn()=>('preg_match')('/a/','a',matches:1,flags:g(3)),
 fn()=>$u(b:g(2),a:$o->x), fn()=>$u(...['a'=>1]), fn()=>$u(...[1],b:g(3)), fn()=>$u(b:g(3),a:$q=5), fn()=>$u(b:g(3),a:null??5),
 fn()=>$u(b:g(3),a:new M), fn()=>$u(b:g(3),a:$o?->x), fn()=>$u(b:g(3),a:(function(){return 1;})()), fn()=>$u(b:g(3),a:__LINE__),
] as $i=>$f){ echo "#$i\n"; try{$f();}catch(Error $e){echo get_class($e),': ',$e->getMessage(),"\n";}}
