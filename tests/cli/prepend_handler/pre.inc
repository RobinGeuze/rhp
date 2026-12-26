<?php
var_dump(class_exists('Main', false), function_exists('mf'));
set_error_handler(function ($n, $m, $f, $l) {
    echo "[$n $m $l]\n";
    if (isset($GLOBALS['thr'])) throw new Exception($m);
});
register_shutdown_function(function () {
    echo "shutdown "; var_dump(function_exists('mf'), class_exists('Main', false));
});
function clash() {}
$pv = 5;
