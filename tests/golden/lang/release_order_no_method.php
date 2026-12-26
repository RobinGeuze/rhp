<?php
class D{function __construct(public $n){} function __destruct(){echo "~$this->n\n";}}
// What is called without such a method goes before the frame's variables.
function r($x){return $x;}
function a(){$o=new D('o'); [new D('t')]->m();}
function b(){$o=new D('o'); r([new D('t')])->m();}
function c(){$o=new D('o'); r([new D('t')])->m(1);}
function d(){$o=new D('o'); r([new D('t')])->m(new D('arg'));}
function e(){$o=new D('o'); (new D('t'))->m();}
function g(){$o=new D('o'); r([new D('t')])();}
foreach(['a','b','c','d','e','g'] as $f){echo "-$f\n";try{$f();}catch(Error $e){echo $e->getMessage(),"\n";unset($e);}}
