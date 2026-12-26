<?php
// An undefined variable at the end of a chain of assignments warns once.
set_error_handler(function ($n, $m) { echo "  $n: $m
"; return true; });
$x=$u=$u2; echo "|\n"; function t(){ $x=$u=$u2; echo "|\n"; $r=($x=$u=$u3); echo "|\n"; $a=$b=$c=$d; echo "|\n"; return $q=$w=$z; } t(); echo "|\n"; $r=($x=$u=$u9); echo "|\n"; $o=new stdClass; $o->a=$o->b=$n1; echo "|\n"; $arr['k']=$v=$n2; echo "|\n"; echo $v=$n3; if($i=$j=$n4){} echo "|\n"; f2($m=$n5); function f2($x){}

