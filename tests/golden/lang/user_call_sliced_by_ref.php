<?php
// The warning of a by-reference parameter comes while the sliced array is whole.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{function __construct(public $n){} function __destruct(){echo "d{$this->n}\n";}}
function f(){return [new D(1),new D(2),new D(3)];}
function byref(&$x){echo "in\n"; $x=1;}
call_user_func_array('byref', array_slice(f(),1,1)); echo "-\n";
call_user_func('byref', new D(9)); echo "-\n";
