<?php

// isset(), empty() and ?? of A::$$name with an undefined $name.
set_error_handler(function ($n, $m, $f, $l) { echo "[$l: $m]\n"; return true; });
class A { static $s = ['k' => 2]; static $n; }
var_dump(isset(A::$$c), empty(A::$$c), A::$$c ?? 5, isset(A::$$c['k']), empty(A::$$c['k']));
$k = 's'; var_dump(isset(A::$$k), isset(A::$$k['k']), empty(A::$$k['z']));
$k = 'n'; var_dump(isset(A::$$k), empty(A::$$k));
set_error_handler(function ($n, $m) { throw new Exception($m); });
try { var_dump(isset(A::$$c)); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
