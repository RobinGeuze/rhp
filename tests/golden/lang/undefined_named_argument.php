<?php
// An undefined variable as a named argument: a by-value parameter warns, a by-reference one creates it.
set_error_handler(function ($n, $m) { echo "  $n: $m
"; return true; });
function f($a=1,$b=2){ return $a; } class O{ public $p=1; static function s($a){ } function m($a){} function __construct($a=0){} }
echo "1:"; var_dump(f(a:$u)); var_dump(array_key_exists('u',get_defined_vars()));
function t(){ echo "2:"; f(a:$u1); f(1,b:$u2); O::s(a:$u3); $o=new O(a:$u4); $o->m(a:$u5); $n='f'; $n(a:$u6); strlen(string:$u7); $c=fn($a)=>1; $c(a:$u8); (new O)->m(a:$arr['x']); f(a:$o->nope); var_dump(array_keys(get_defined_vars())); } t();

