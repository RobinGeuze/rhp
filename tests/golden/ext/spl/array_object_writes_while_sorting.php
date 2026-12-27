<?php
// Writes to an ArrayObject from its own sort callback are refused, whichever way they are made.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
$o = new ArrayObject([3,1,2]);
$i=0;
foreach (['$o[0]++;','$o[0][1]=1;','unset($o[0]);','$o[]=1;','$o[0]=1;','$o[0].="x";','$r=&$o[0];'] as $c) {
$o = new ArrayObject([3,1,2]); $n=0;
$o->uasort(function($a,$b) use ($o,$c,&$n){ if(!$n++) { try { eval($c); } catch (Throwable $e) { echo get_class($e),$e->getMessage(),"\n"; } } return $a<=>$b; });
var_dump($o);
}
