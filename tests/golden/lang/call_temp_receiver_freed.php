<?php
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
// The object a method is called on, or the closure called, is freed when the call
// returns, not at the end of the statement.
class D{public $n; function __construct($n){$this->n=$n;} function __destruct(){echo "[~{$this->n}]";} function m($x=0){return $x+1;} function __invoke($x=0){return $x*2;} function me(){return $this;} function thr(){throw new Exception('x');} function f(){return fn($x)=>$x;}
 #[NoDiscard] function nd(){return 1;} static function st($x=1){return $x;} function &r(){ static $z=1; return $z;} function gen(){ yield 1; yield 2; }}
function mk($n){return new D($n);}
function f2(){ echo mk('a')(4), "x\n"; echo (new D('b'))(...[5]), "x\n"; echo mk('c')->m(x: 3), "x\n"; $m='m'; echo mk('d')->$m(3), "x\n"; echo mk('e')->$m(...[3]), "x\n"; }
function f3(){ mk('a')->nd(); mk('b')?->nd(); (void)mk('c')->nd(); echo "3\n"; }
function f4(){ try { echo mk('a')->thr(), "no"; } catch (Exception $e) { echo "caught\n"; } echo "4\n"; }
function f5(){ echo mk('a')->me()->me()->m(), "\n"; $x = mk('b')->me(); echo "5\n"; }
function f6(){ foreach (mk('a')->gen() as $v) { echo $v; } echo "6\n"; }
function f7(){ $a = [mk('a')->m(), mk('b')->m()]; echo "7\n"; $s = "x".mk('c')->m()."y".mk('d')->m()."\n"; echo $s; }
function f8(){ $r = &mk('a')->r(); echo "8\n"; echo mk('b')->m(mk('c')->m()), "\n"; }
function f9(){ return mk('a')->m() ?: 3; }
function f10(){ $z = mk('a')->m() ?? 'q'; echo $z,"\n"; echo match(mk('b')->m()) {1=>"one\n", default=>"d\n"}; echo (mk('d'))->m() . "\n"; echo mk('e') |> (fn($x)=>$x->m()), "\n"; echo 5 |> mk('f')->m(...), "\n"; }
function f11(){ for ($i=0;$i<mk('a')->m();$i++) echo "l"; do { echo "d"; } while(mk('b')->m()>2); echo "\n"; }
function f12(){ $x=['k'=>mk('a')]; echo $x['k']->m(),"\n"; $x=null; echo "12\n"; echo [mk('b')][0]->m(),"\n"; echo (true?mk('c'):0)->m(),"\n"; ($q=mk('e'))->m(); echo "end\n"; }
for($i=2;$i<13;$i++){ echo "== $i\n"; ("f$i")(); echo "\n"; }
