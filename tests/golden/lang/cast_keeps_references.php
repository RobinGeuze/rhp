<?php
// (object) and (array) keep the references of their source.
function f() { $foo = 'bar'; $bar = ['foo' => &$foo, 'x' => 1]; $baz = (object)$bar; $baz->foo = 'tab'; $baz->x = 2; var_dump($bar, $foo); unset($bar); var_dump($baz); }
f();
function g() { $a = 1; $arr = ['a' => &$a]; unset($a); $o = (object)$arr; $o->a = 5; var_dump($arr); $b = $arr; $b['a'] = 7; var_dump($arr, $o); }
g();
function h() { $a = 1; $arr = ['a' => &$a, 3 => 4, "n" => null]; settype($arr, 'object'); $arr->a = 2; var_dump($a, $arr, $arr->{3}); }
h();
function i() { $a = 1; $o = (object)['a' => &$a]; $c = clone $o; $c->a = 3; var_dump($a); $x = (array)$o; $x['a'] = 9; var_dump($a); $o2 = (object)$x; $o2->a = 10; var_dump($a, $o == $o2); foreach ($o as &$v) $v = 11; var_dump($a); }
i();
function j() { $a = new stdClass; $arr = ['self' => &$a]; $a = (object)$arr; var_dump($a); }
j();
function k() { $o = new stdClass; $o->z = 1; $r = &$o->z; $x = (array)$o; $r = 5; var_dump($x); $q = (object)$x; $r = 6; var_dump($q); }
k();
function l() { $a=['k'=>1]; foreach ($a as &$v); $o = (object)$a; $v = 3; var_dump($o); unset($o, $v); $o = (object)$a; $a['k'] = 4; var_dump($o, $a); }
l();
function repro(){ $foo='bar'; $bar=['foo'=>&$foo]; $baz=(object)$bar; $baz->foo='tab'; var_dump($bar['foo'],$foo); 
 $o=new stdClass; $o->a=&$foo; $arr=(array)$o; $arr['a']='Z'; var_dump($o->a); $c=(array)$baz; $k='foo'; $c[$k]='Q'; var_dump($foo,$baz->foo); }
function repro2(){ $foo='bar'; $bar=['foo'=>&$foo]; $baz=(object)$bar; $c=(array)$baz; foreach(array_keys($c) as $k) $x=$c[$k]; $baz->foo='tab'; var_dump($bar['foo']); }
repro(); repro2();
