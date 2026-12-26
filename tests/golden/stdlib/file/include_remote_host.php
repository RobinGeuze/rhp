<?php
// file:// with a host, in the include family.
set_error_handler(function ($n, $m) { echo "  $n: $m\n"; return true; });
ini_set('include_path', '.');
var_dump(include 'file://i.php', include_once 'file://i.php');
try {
    require 'file://i.php';
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
