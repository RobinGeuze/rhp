<?php
// xmlrpc_errors: a displayed error is an XML-RPC fault.
echo $undefined, "\n";
ini_set('xmlrpc_error_number', '12abc');
trigger_error("a <b>\0c", E_USER_NOTICE);
echo "\n";
function f() { throw new Exception('last'); }
f();
