<?php
// The element is the array itself.
foreach(['end','current','reset','next','prev','array_pop','array_shift','key'] as $f){ $a=[0,1,2]; $a[0]=&$a; $a[1]=&$a; $a[2]=&$a; echo $f,' '; $x=$f($a); echo gettype($x),"\n"; }
$p = [1, 2]; $p[1] = &$p; next($p); var_dump(count(end($p)), key($p));
