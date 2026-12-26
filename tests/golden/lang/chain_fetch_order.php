<?php
// Every key of a chain runs before its first fetch (delayed oplines), but for
// what stands before a ?->; under isset(), empty() and ?? as in a plain read.
class G implements ArrayAccess { public $n; public $arr=['k'=>['k'=>1]]; public $o; function __construct($n){$this->n=$n;} function __destruct(){echo "~$this->n\n";} function __isset($k){echo "isset $k\n"; return true;} function __get($k){ echo "get $k\n"; return ['k'=>new G('g'.$k)];}  function offsetExists($k):bool{echo "gex\n"; return true;} function offsetGet($k):mixed{echo "gog\n"; return $this;} function offsetSet($k,$v):void{echo "gos\n";} function offsetUnset($k):void{} }
class A implements ArrayAccess { public $n; function __construct($n){$this->n=$n;} function __destruct(){echo "~$this->n\n";} function offsetExists($k):bool{echo "ex\n"; return true;} function offsetGet($k):mixed{echo "og\n"; return new G('d');} function offsetSet($k,$v):void{} function offsetUnset($k):void{} static $s=['k'=>['k'=>2]]; }
function f($x='f'){ echo "$x()\n"; return 'k'; }
function g($x='g'){ return new G($x); } function a($x='a'){ return new A($x);} 
function k($x='k'){ return new G($x); }
$t=0; function t(){ global $t; echo "-- ",++$t,"\n"; }
function run(){
$o=new G('v'); $a=new A('V'); $o->o=$o; $n=null; $arr=['k'=>['k'=>$o]]; $gg='arr';
t(); var_dump(isset($o->x[f()]));
t(); var_dump(isset($o->x[f()]->y[f('2')]));
t(); $o->x[f()] ?? 1;
t(); $o->x[f()]->y[f('2')] ?? 1;
t(); empty($o->x[f()]);
t(); empty($a[f()]->x[f(2)]);
t(); isset($a[f()]->x[f(2)]);
t(); $a[f()]->x["k"] ?? 1;
t(); isset(g()->arr[k()->n]);
t(); isset(g()?->arr[k()->n]);
t(); g()?->arr[k()->n] ?? 1;
t(); g()?->arr[k()->n]?->x[f(2)] ?? 1;
t(); g()->arr[k()->n]['z']->x[f(2)] ?? 1;
t(); isset(A::$s[f()][f()]);
t(); isset($arr[f()][f(2)]->x[f()]);
t(); $arr[f()][f(2)]->x[f()] ?? 1;
t(); isset($$gg[f()][f(2)]->x[f()]);
t(); isset($o->o->o->{f()}[f(2)]);
t(); isset($o->o?->o->{f()}[f(2)]);
t(); isset($o->x['k']?->y[f(2)]);
t(); isset($o->x['k']->o?->y[f(2)]);
t(); isset($o->x[f(1)]?->o?->y[f(2)]);
t(); $o->x[f(1)]?->arr?->y[f(2)] ?? 1;
t(); isset($a[f()][f(2)]);
t(); isset(a()[f()]->x[f(2)]);
t(); isset(a()[k()->n]->arr[k()->n]);
t(); a()[k()->n]->arr[k()->n] ?? 2;
t(); isset($u[f()][$u2]->x[$u3]);
t(); empty($o->{f(1)}[f(2)]);
t(); isset($o->arr[$o->x['k']->n]);
t(); $GLOBALS[f()][f(2)] ?? 1;
t(); isset($GLOBALS[f()]->x[f(2)]);
t(); isset(A::$s[$u][f()]);
t(); isset(A::${f('s')}[f(2)]);
t(); isset($o->x[f(1)]::$s[f(2)]);
t(); $o->x[f()]->y[f('2')] ??= 1;
t(); $r = $o->x[f()]?->y[f('2')];
t(); $r = $o->x[f()]->y[f('2')];
t(); $r = g()->arr[k()->n];
t(); $r = g()?->arr[k()->n];
}
set_error_handler(function ($n, $m) { echo "W $m\n"; return true; });
run();
