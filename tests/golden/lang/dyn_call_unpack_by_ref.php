<?php
// `$f(...$a)`: a by-reference parameter of a builtin gets the array element.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
$f='parse_str'; $a=['a=1',null]; $f(...$a); var_dump($a);
$f='preg_match'; $a=['/a/','a',null]; $f(...$a); var_dump($a);
$f='sort'; $a=[[3,1]]; $f(...$a); var_dump($a);
function u(&$x){$x=9;} $f='u'; $a=[1]; $f(...$a); var_dump($a);
$f=fn(&$x)=>$x=7; $a=[1]; $f(...$a); var_dump($a);
class C { function m(&$x){$x=5;} static function s($a,&...$x){$x[0]=5;} function __invoke(&$q){$q='i';}}
$f=[new C,'m']; $a=[1]; $f(...$a); var_dump($a);
$f='C::s'; $a=[1,2]; $f(...$a); var_dump($a);
$f=new C; $a=[1]; $f(...$a); var_dump($a);
$f=sort(...); $a=[[3,1]]; $f(...$a); var_dump($a);
$f='sort'; $a=['array'=>[3,1]]; $f(...$a); var_dump($a);
$f=[new C,'m']; $a=['x'=>1]; $f(...$a); var_dump($a);
$f='sort'; $x=[2,1]; $f(array: $x); var_dump($x);
$o=new C; $m='m'; $a=[1]; $o->$m(...$a); var_dump($a);
$a=[1,2]; C::s(...$a); var_dump($a);
$n='s'; $a=[1,2]; C::$n(...$a); var_dump($a);
$f='sort'; $a=[[3,1]]; $b=$a; $f(...$a); var_dump($a,$b);
$f='sscanf'; $a=["1 2","%d %d",0,0]; $f(...$a); var_dump($a);
$f='array_multisort'; $a=[[3,1],[2,1]]; $f(...$a); var_dump($a);
function g(){ yield [2,1]; } $f='sort'; try{ var_dump($f(...g())); }catch(Error $e){echo $e->getMessage();}
$a=[new C,'m']; $z=[1]; $a(...$z, ...[]); var_dump($z);
$f='C::nope'; $a=[1]; try{ $f(...$a);}catch(Error $e){echo $e->getMessage(),"\n";}
