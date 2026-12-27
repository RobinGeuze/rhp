<?php
// What an output handler returned stands when a destructor of its locals throws.
class T { function __destruct() { throw new Exception('destructor'); } }
ob_start(function ($b) { $z = new T; return strtoupper($b); });
echo "text ";
try { ob_end_flush(); } catch (Exception $e) { echo $e->getMessage(), "\n"; }
echo "end\n";
