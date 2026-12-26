<?php
// The JIT's limits refuse values out of their range, with a warning.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
foreach ([
    'opcache.jit_max_recursive_returns', 'opcache.jit_max_recursive_calls', 'opcache.jit_max_loop_unrolls',
    'opcache.jit_max_trace_length', 'opcache.jit_max_polymorphic_calls', 'opcache.jit_hot_side_exit',
    'opcache.jit_blacklist_root_trace', 'opcache.jit_blacklist_side_trace',
] as $name) {
    foreach (['-1', '0', '3', '5x', '10', '256', '2000'] as $value) {
        echo "$name=$value: ";
        var_dump(ini_set($name, $value) !== false, ini_get($name));
    }
}
