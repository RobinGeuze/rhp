<?php
use BcMath\Number;
function i($o){ echo spl_object_id($o)," "; }
for($i=0;$i<4;$i++){ $r = 100 ** new Number(2); i($r); } echo "a\n"; unset($r);
for($i=0;$i<4;$i++){ $r = new Number(2)*3; i($r); } echo "b\n"; unset($r);
$n=new Number(3);
for($i=0;$i<4;$i++){ $r = $n*3; i($r); } echo "c\n"; unset($r);
for($i=0;$i<4;$i++){ $r = $n+new Number(1); i($r); } echo "d\n"; unset($r);
foreach([1,2,3] as $k){ i($n**$k); } echo "e\n";
$x=[1,2]; foreach($x as $e){ $r=$n->pow($e); i($r); $r=$n**$e; i($r); $r=$n/$e; i($r); $r=$n%$e; i($r);} echo "f\n"; unset($r);
for($i=0;$i<4;$i++){ $r = gmp_init(2)*3; i($r); } echo "g\n"; unset($r);
for($i=0;$i<4;$i++){ $r = 3+gmp_init(2); i($r); } echo "h\n"; unset($r);
for($i=0;$i<4;$i++){ $r = -gmp_init(2); i($r); $r=~gmp_init(2); i($r); $r=+gmp_init(2); i($r); } echo "i\n"; unset($r);
