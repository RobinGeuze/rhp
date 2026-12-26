<?php
// error_log() cuts a message at its first NUL, but not in a file of its own.
$f = tempnam(sys_get_temp_dir(), 'el'); ini_set('error_log', $f); ini_set('log_errors', 1);
error_log("abc\0def"); error_log("line\nb"); echo preg_replace('~^\[.*?\]~m', '[]', file_get_contents($f)); 
error_log("q\0r", 3, $f); echo json_encode(substr(file_get_contents($f), -5)); unlink($f);
