<?php
// clone() with a property it may not set: the copy is freed after the
// error exists, so the id after it is free again.
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s), 1);
class A{ public int $a=1; public readonly int $b; } $x=new A; try{ clone($x,['a'=>'z']); }catch(Error $e){ echo $e,"\n"; } var_dump(new A);
function w($x,$v) { return clone($x, $v); } try { w($x,['b'=>5]); }catch(Error $e){ echo $e,"\n"; } try { $f='clone'; array_map(clone(...),[$x,5]); }catch(Error $e){ echo $e,"\n"; }
