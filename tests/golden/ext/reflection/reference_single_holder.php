<?php
// fromArrayElement(): a reference only its slot holds is none.
function r($a){ $o=[]; foreach($a as $k=>$_) $o[]=(int)(ReflectionReference::fromArrayElement($a,$k)!==null); echo implode($o),"\n"; }
$a=[1,2,3]; foreach($a as &$v){} r($a); unset($v); r($a);
$a=[new stdClass,2,3]; foreach($a as &$w){} r($a);
$a=[[],2,3]; foreach($a as &$w2){} r($a);
$a=(array)json_decode('{"0":{},"1":null}'); foreach($a as &$x){} r($a); var_dump($a);
$a=(array)(object)['a'=>1,'b'=>2]; foreach($a as &$y){} r($a);
$o=(object)['a'=>1,'b'=>2]; foreach($o as &$z){} r((array)$o);
$a=(array)json_decode('{"0":1,"1":null}'); foreach($a as &$x2){} r($a); $x2=9; r($a); $b=$a; foreach($b as &$x3){} r($a); r($b);
