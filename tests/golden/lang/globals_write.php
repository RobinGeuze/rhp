<?php
// Writes through $GLOBALS to variables that do not exist, and references
// made through it.
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s), 1);
function f(){ try{ $GLOBALS['zzz']->p['a']=1; }catch(Error $e){ echo $e->getMessage(); }  $GLOBALS['zz1']['a']=1; $GLOBALS['zz2'][]=1; $GLOBALS['zz3'].='a'; try{ $GLOBALS['zz4']->p++; }catch(Error $e){ echo $e->getMessage(); } $r=&$GLOBALS['zz5']; unset($GLOBALS['zz6']->a); } f();
echo "\n";
$a=['r'=>1]; function f2(&$x){ $GLOBALS['rr']=&$x['r']; } f2($a); var_dump($a); $GLOBALS['rr']=5; var_dump($a);
