<?php
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s));
session_save_path(sys_get_temp_dir()); ini_set('session.use_cookies', 0); session_cache_limiter(''); session_start(); $_SESSION[5]=1; $_SESSION['a']=2; var_dump(session_encode()); var_dump(session_decode('q|i:1;')); var_dump(session_decode('junk')); session_destroy(); echo "end\n";
