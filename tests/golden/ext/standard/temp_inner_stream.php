<?php
// The stream inside php://temp is a resource that fclose() refuses.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
$f = fopen('php://temp', 'r+');
$all = get_resources();
$inner = end($all);
var_dump($inner === $f, get_resource_type($inner), fclose($inner), get_resource_type($inner));
var_dump(fclose($f), get_resource_type($inner));
