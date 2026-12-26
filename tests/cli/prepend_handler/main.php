<?php
class Main { function __construct() { return 1; } }
function mf(int $a = null) {}
echo "main $pv\n";
$c = function () { return 7; };
echo $c(), "\n", (new class { public $x = 3; })->x, "\n";
