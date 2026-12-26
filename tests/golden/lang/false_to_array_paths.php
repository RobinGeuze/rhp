<?php
// A false that becomes an array: with the deprecation or, behind a reference,
// without; and what is left when the handler throws.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
foreach([0,1] as $thr){
if($thr) set_error_handler(function($n,$m){echo "[$m]"; throw new Exception($m);}); else set_error_handler(function($n,$m){echo "[$m]"; return true;});
function_exists('w') || eval('function w($f){  try{ $f(); }catch(Throwable $e){echo get_class($e),": ",$e->getMessage(),$e->getPrevious()?"<-".$e->getPrevious()->getMessage():""; } echo json_encode($GLOBALS["z"]),"\n";}');
foreach(['$b[]->a++','$b[]->a=1','$b[1]->a=1','$b[1]->a.=1','$b[1][2].=1','$b[1][2]=1','$b[][2]=1','$b[1]=1','$b[1].=1','$x=&$b[1]','unset($b[1][2])','unset($b[1])','unset($b[$u][1])','$b[1][2][3]=1','$b[1]??=1','$b[1][2]??=1','$b[1]++','$b[1][2]++'] as $c){
 echo "local $c: "; w(eval("return function(){ \$b=false; try { $c; } finally { \$GLOBALS['z']=\$b; } };"));
 echo "ref $c: "; w(eval("return function(){ \$q=false; \$b=&\$q; try { $c; } finally { \$GLOBALS['z']=\$b; } };"));
 echo "prop $c: "; w(eval("return function(){ \$o=new stdClass; \$o->b=false; try { ".str_replace('$b','$o->b',$c)."; } finally { \$GLOBALS['z']=\$o; } };"));
 echo "elem $c: "; w(eval("return function(){ \$o=[false]; try { ".str_replace('$b','$o[0]',$c)."; } finally { \$GLOBALS['z']=\$o; } };"));
}}
