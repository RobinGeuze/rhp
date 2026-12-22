<?php
// With upload progress on, the session settings are fixed: the progress of
// an upload is written before the script could change them.
ob_start();
foreach (['name' => 'X', 'save_path' => '/tmp', 'gc_divisor' => 10, 'use_strict_mode' => 1, 'lazy_write' => 0] as $k => $v) {
    try {
        var_dump(ini_set("session.$k", $v));
    } catch (Error $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
    var_dump(ini_get("session.$k"));
}
foreach (['session_name' => 'X', 'session_save_path' => '/tmp', 'session_cache_limiter' => 'public', 'session_module_name' => 'files'] as $f => $v) {
    try {
        var_dump($f($v));
    } catch (Error $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
try {
    var_dump(session_start(['name' => 'Y']));
} catch (Error $e) {
    echo $e::class, ': ', $e->getMessage(), "\n";
}
var_dump(session_name(), session_status());
