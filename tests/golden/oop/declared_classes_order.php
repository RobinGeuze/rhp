<?php
// get_declared_classes(): a file's classes as they end, anonymous ones too.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
$n=array_search("A1",get_declared_classes());
class A1{} $x=new class{}; class B1 extends A1{} $y=new class extends B1{}; interface I{} class C1 implements I{} if(1){class E1{}} $z=new class implements I{}; function ff(){return new class{};} 
$p=fn($c)=>preg_replace('/@anonymous.*/s','@anonymous',$c);
print_r(array_map($p,array_slice(get_declared_classes(),$n))); ff(); print_r(array_map($p,array_slice(get_declared_classes(),$n)));
class Out{ function m(){ return new class{}; } } trait T1{} enum En{case A;} function q(){ class InF{} } if(0){ class Nev{} } abstract class Ab{ abstract function z(); }
$n=new class extends Ab{ function z(){ return new class extends Ab{function z(){}}; } }; interface Late{} class Z9 implements Late{}
$p=fn($c)=>preg_replace('/@anonymous.*/s','@anonymous',$c); $l=fn($x)=>implode(' ',array_map($p,array_slice($x,array_search('Out',$x)?:0)));
echo $l(get_declared_classes()),"\n"; q(); $n->z(); (new Out)->m(); echo $l(get_declared_classes()),"\n"; class_alias('Out','OutAlias'); eval('class Ev{} $e=new class{}; class Ev2{}'); echo $l(get_declared_classes()),"\n";
