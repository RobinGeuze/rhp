<?php
// What call_user_func() and $f() leave of [new D, 'static'] before the call.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class D{static function s(){echo "s\n";} static function t(...$a){echo "t\n";} function i(){echo "i\n";} function __destruct(){echo "d\n";}}
call_user_func([new D,'s']); echo "-\n";
call_user_func([new D,'t'],1,2); echo "-\n";
call_user_func([new D,'i']); echo "-\n";
call_user_func_array([new D,'s'],[]); echo "-\n";
call_user_func_array([new D,'t'],[new D]); echo "-\n";
[new D,'s'](); echo "-\n";
$f='call_user_func'; $f([new D,'s']); echo "-\n";
array_map([new D,'s'],[1,2]); echo "-\n";
