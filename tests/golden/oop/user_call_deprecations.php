<?php
// call_user_func checks its callback, deprecations included, before its
// arguments run.
class P { function f($x = 0) { return "P$x"; } static function s($x = 0) { return "S$x"; } }
class C extends P { function f($x = 0) { return "C$x"; } static function s($x = 0) { return "CS$x"; }
 function go() { 
   echo call_user_func([$this, 'parent::f'], e(1)), "\n";
   echo call_user_func(['C', 'parent::f'],
     e(1)), "\n";
   echo call_user_func('parent::s', e(1)), "\n";
   echo call_user_func_array(['self', 's'], [e(1)]), "\n";
   echo call_user_func('static::s', 1), "\n";
   echo call_user_func(['C', 'parent::nope'], e(1)), "\n";
 } }
function e($x) { echo "e$x\n"; return $x; }
set_error_handler(function($n, $m, $f, $l) { echo "[$m @$l]\n"; return true; });
try { (new C)->go(); } catch (Error $e) { echo $e->getMessage(), $e->getLine(), "\n"; }
set_error_handler(function($n, $m, $f, $l) { throw new Exception("$m $l"); });
try { (new C)->go(); } catch (Exception $e) { echo $e->getMessage(), $e->getLine(), "\n"; }
class D extends P { function a() { echo call_user_func([$this, 'parent::f'], e(1)); } function b() { $c = [$this, 'parent::f']; echo call_user_func($c, e(1)); } static function c() { echo call_user_func('static::s', e(1)); } static function d() { echo call_user_func_array('static::' . 's', [e(1)]); }  function f1() { echo call_user_func($this->q(), e(1)); } function q() { return [$this, 'parent::f']; } static function g() { echo call_user_func('static::nope', e(1)); } }
foreach (['a', 'b', 'c', 'd', 'f1', 'g'] as $m) try { (new D)->$m(); } catch (Throwable $e) { do { echo get_class($e), $e->getMessage(), $e->getLine(), "\n"; } while ($e = $e->getPrevious()); }
