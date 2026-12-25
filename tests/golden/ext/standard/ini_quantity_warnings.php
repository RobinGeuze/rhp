<?php
// ini_set() warns about a malformed quantity (OnUpdateLong).
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
foreach (['default_socket_timeout', 'error_log_mode', 'unserialize_max_depth', 'xmlrpc_error_number', 'syslog.filter', 'pcre.backtrack_limit'] as $name) {
    var_dump(ini_set($name, '5x') !== false, ini_get($name));
}
var_dump(ini_set('syslog.filter', 'raw'), ini_get('syslog.filter'));
