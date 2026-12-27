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

// Its handler warns about the quantity before the deprecation.
var_dump(ini_set('intl.error_level', '5x'), ini_get('intl.error_level'));
var_dump(ini_set('intl.error_level', 'x'), ini_get('intl.error_level'));
// OnUpdateScriptEncoding refuses everything without zend.multibyte.
var_dump(ini_set('zend.script_encoding', 'UTF-8'), ini_get('zend.script_encoding'));
