<?php
// A superglobal unset through $GLOBALS and assigned again is the same variable in every frame.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class A { function s(){ foreach ($GLOBALS as $k=>$v) { if (in_array($k,['_SERVER','argv','argc','keep'])) continue; unset($GLOBALS[$k]); } 
 $_GET=[]; $_POST=[]; $_SESSION=['t'=>1]; $_COOKIE=[]; $_FILES=[]; $_REQUEST=[]; }
 function t(){ $k = array_keys($GLOBALS); sort($k); var_dump(isset($_SESSION), $k); echo $_SESSION['t'],"\n"; } }
$x=1;
function g(){ $a=new A; $a->s(); $a->t(); $a->s(); $a->t(); } 
g();
function f2(){ unset($GLOBALS['_GET']); $_GET=['a'=>1]; var_dump($GLOBALS['_GET'], $_GET); }
f2();
function w(){ $_POST=['b'=>1]; } function r(){ var_dump($_POST, isset($GLOBALS['_POST'])); }
function u(){ unset($GLOBALS['_POST']); } 
u(); w(); r(); w(); u(); r(); 
function v(){ $_COOKIE=[1]; u2(); $_COOKIE=[2]; var_dump($GLOBALS['_COOKIE'] ?? 'none'); u2(); $_COOKIE['x']=3; var_dump($GLOBALS['_COOKIE'] ?? 'none'); $r=&$_COOKIE; u2(); var_dump($_COOKIE); $_COOKIE[]=9; var_dump($r, $_COOKIE); unset($_COOKIE); var_dump(isset($_COOKIE)); $_COOKIE=5; var_dump($GLOBALS['_COOKIE']);}
function u2(){ unset($GLOBALS['_COOKIE']); } v();
unset($_FILES); $_FILES=[7]; r2(); function r2(){ var_dump($_FILES);} unset($GLOBALS['_FILES']); $_FILES=[8]; r2(); foreach([1,2] as $_REQUEST) {} r3(); function r3(){var_dump($_REQUEST);}
