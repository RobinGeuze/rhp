<?php
error_log('in the request');
$log = file_get_contents(ini_get('error_log'));
unlink(ini_get('error_log'));
echo preg_replace('/^\[\S+ \S+ /m', '[', $log);
