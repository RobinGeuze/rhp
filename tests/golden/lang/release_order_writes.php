<?php
// The operands of reads and writes through a temporary go in the order of the
// opcodes: the assigned value, the key, then the container. Extra and variadic
// arguments go before the $this of a call.
ob_start(fn ($out) => str_replace(__DIR__ . "/", "", $out));
class A implements ArrayAccess { public $arr=[]; public $o; function __construct(public $n){} function __destruct(){echo "~{$this->n}\n";} function offsetGet($o):mixed{return 1;} function offsetSet($o,$v):void{echo "oset\n";} function offsetExists($o):bool{return true;} function offsetUnset($o):void{} function __get($n){return 1;} function __set($n,$v){echo "set\n";} function __isset($n){return true;} function __unset($n){} function m(...$a){return 1;} }
function o($n='o'){ return new A($n); }
function ar(){ return [new A('in')]; }
$i=0;
function t($n){ echo "-- $n\n"; }
t(1); o()->zz = o('v');
t(2); o()->arr = o('v');
t(3); $r = (o()->arr = o('v')); unset($r);
t(4); o()[o('k')] = o('v');
t(5); $r = (o()[o('k')] = o('v')); unset($r);
t(6); o()[] = o('v');
t(7); $x = o()[o('k')];
t(8); o()[o('k')];
t(9); isset(o()[o('k')]);
t(10); var_dump(empty(o()[o('k')]));
t(11); $x = o()[o('k')] ?? 5;
t(12); unset(o()[o('k')]);
t(13); unset(o()->zz);
t(15); o()->arr[1] = o('v');
t(16); o()->arr[1][2] = o('v');
t(17); o()->o = 5;
t(18); o()->zz .= 'x';
t(19); o()[1] .= 'x';
t(20); o()[1]++;
t(21); o()->zz++;
t(22); $x = &o()->arr; unset($x);
t(23); o()->{'a'.'b'} = o('v');
t(24); $a = new A('a'); $a[o('k')] = o('v');
t(25); $x = $a[o('k')];
t(26); $a[o('k')] ??= o('v');
t(27); try { $x = [1,2][o('k')]; } catch (Error $e) { unset($e); }
t(30); var_dump(isset($a[o('k')]));
t(31); o()->o = [o('v')];
t(32); $x = o()->m(o('p'), o('q'));
t(33); o()->arr[o('k')->n] = o('v');
t(34); o()->arr[o('k')->m()] ??= o('v');
t(35); [$x] = [o('e')]; [$x, $y] = [1, o('f')]; unset($y);
t(36); [o('k')->n => $x] = o();
t(37); foreach (o() as $k => $v) {echo $k,"\n";} unset($v,$k);
t(38); static fn() => 1; (fn($x) => 1)(o('p'));
t(39); $x = o()?->arr[o('k')->n] ?? 1;
t(40); o()->o ??= o('v');
t(41); o()->arr[] = o('v');
class F { function __destruct(){echo "~F\n";} function f($a,$b){ return 1; } function v(...$a){ return 1; } function u(){} static function s($a, $b){} }
function f($a,$b){} function mf(){return new F;}
t(50); $x = mf()->f(o('p'), o('q'));
t(51); mf()->f(o('p'), o('q'));
t(52); mf()->v(o('p'), o('q'));
t(53); $x = mf()->v(o('p'), o('q'));
t(54); $x = mf()->u(o('p'), o('q'));
t(55); $x = f(o('p'), o('q'));
t(56); (new F)::s(o('p'), o('q'));
t(57); $wm = new WeakMap; $h = new stdClass; $q = new stdClass; $q->k = $h; $wm[$q->k] ??= o('wm'); echo count($wm), "\n"; unset($wm);
t(58); $x = "a{$a[o('k')]}b";
t(59); $x = o()[o('k')][o('l')] ?? 1;
t(60); unset(o()->arr[o('k')->n]);
t(61); [$b[o('k')->n], $c] = [1, 2];
t(62); $a[o('k1')] = $a[o('k2')] = o('v');
t(63); $b = []; $b[mk1(o('x'))] = o('v'); function mk1($x){ return 5; } unset($b);
class A2 { public $n; function __construct($n){$this->n=$n;} function __destruct(){echo "~{$this->n}\n";} function m(...$a){return 1;} function f($a){return 1;} }
function o2($n='o'){ return new A2($n); }
class B2 { public $n='B'; function __destruct(){echo "~{$this->n}\n";} function m(...$a){return 1;} }
function b2(){ return new B2; }
echo "1\n"; $x = o2()->m(o2('p'), o2('q'));
echo "2\n"; $x = b2()->m(o2('p'), o2('q'));
echo "3\n"; $x = o2()->f(o2('p'));
echo "4\n"; $x = (new B2)->m(o2('p'), o2('q'));
echo "5\n"; o2()->m(o2('p'), o2('q'));
class A3 { public $n; function __construct($n){$this->n=$n;} function __destruct(){echo "~{$this->n}\n";} function m(...$a){return 1;} function g(){ $z = [new A3('p'), new A3('q')]; return 1; } function k($a){return 1;} function l($a){ return $a;} }
function o3($n='o'){ return new A3($n); }
echo "1\n"; $x = o3()->m(o3('p'));
echo "2\n"; $x = o3()->g();
echo "3\n"; $x = o3()->k([o3('p'),o3('q')]);
echo "4\n"; $x = o3()->m(1, o3('q'));
echo "5\n"; $x = o3()->k(1, o3('p'), o3('q'));
