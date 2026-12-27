<?php
// What a closure holds goes with the closure: the registers it was made from keep nothing.
class A{ function __destruct(){ echo "~A "; } }
function at($f){ return false; }
function n($s){ if(1<PHP_VERSION_ID) { if(at(fn()=>$s)) echo 1; } $s=null; echo "n\n"; }
function n2($s){ if(1<PHP_VERSION_ID) { if(at([$s])) echo 1; } $s=null; echo "n2\n"; }
function n3($s){ if(1<PHP_VERSION_ID) { if(at($s)) echo 1; } $s=null; echo "n3\n"; }
function n4($s){ if(1<PHP_VERSION_ID) { if(at(fn()=>$s)) echo 1; } if (0) echo 3; $s=null; echo "n4\n"; }
function n5($s){ if(at(fn()=>$s)) echo 1; $s=null; echo "n5\n"; }
function n6($s){ if(at(fn()=>$s)) echo 1; unset($s); echo "n6\n"; }
function n7($s){ if(is_null(fn()=>$s)) echo 1; $s=null; echo "n7\n"; }
function n8($s){ if(is_callable(fn()=>$s,true)) echo 1; $s=null; echo "n8\n"; }
function n9($s){ if((function()use($s){return 0;})()) echo 1; $s=null; echo "n9\n"; }
function na($s){ while((function()use($s){return 0;})()) echo 1; $s=null; echo "na\n"; }
function nb($s){ if((function()use($s){return 0;})()) {echo 1;} elseif (at(fn()=>$s)) {} $s=null; echo "nb\n"; }
function nc($s){ if(at(at(fn()=>$s))) {} $s=null; echo "nc\n"; }
function nd($s){ $g='at'; if($g(fn()=>$s)) {} $s=null; echo "nd\n"; }
function ne($s){ $g=new B; if($g->at(fn()=>$s)) {} $s=null; echo "ne\n"; }
class B { function at($x){return 0;}}
foreach(['n','n2','n3','n4','n5','n6','n7','n8','n9','na','nb','nc','nd','ne'] as $g) { $g(new A); echo "|\n"; }
function z($s){ if(1<PHP_VERSION_ID) { if(at(fn()=>$s)) echo 1; } echo "a "; $s=null; echo "n\n"; }
function z2($s){ if(1<PHP_VERSION_ID) { if(at(fn()=>$s)) echo 1; } $s=null; echo "n\n"; }
function z3($s){ if(1<PHP_VERSION_ID) { if(at(fn()=>1)) echo 1; } $s=null; echo "n\n"; }
function z4($s){ $t=$s; if(1<PHP_VERSION_ID) { if(at(1)) echo 1; } $t=null; $s=null; echo "n\n"; }
function z5($s){ if(1<PHP_VERSION_ID) { if(at(function() use($s) {})) echo 1; } $s=null; echo "n\n"; }
function z6($s){ if(1<PHP_VERSION_ID) { if(at(fn()=>$s)) echo 1; } $q=1; $z=[$q,$q,$q,$q]; $s=null; echo "n\n"; }
function z7($s){ $q=at(fn()=>$s); $s=null; echo "n\n"; }
foreach(['z','z2','z3','z4','z5','z6','z7'] as $g) { $g(new A); echo "|\n"; }
