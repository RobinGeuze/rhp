<?php
// A numeric variable name in session data stays a string key.
ob_start(fn($out) => str_replace(__DIR__ . '/', '', $out));
ini_set('session.use_cookies', 0);
ini_set('session.save_path', sys_get_temp_dir());
session_id('rhpnumeric' . getmypid());
session_start();
var_dump(session_decode('12|i:5;a|i:6;'));
var_dump($_SESSION);
foreach ($_SESSION as $k => $v) {
    var_dump($k);
}
var_dump(isset($_SESSION['12']), session_encode());
$_SESSION['13'] = 1;
var_dump(session_encode());
session_destroy();
