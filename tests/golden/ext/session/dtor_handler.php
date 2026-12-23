<?php
// A replaced save handler, and $_SESSION's values, are released in place.
ob_start();
class S extends SessionHandler {
    function __construct(public $n) {}
    function __destruct() { echo "~$this->n\n"; }
}
class D { function __destruct() { echo "~D\n"; } }
session_set_save_handler(new S(1), false);
session_set_save_handler(new S(2), false);
echo "a\n"; echo "b\n"; echo "c\n";
session_save_path(sys_get_temp_dir());
session_start(['use_cookies' => 0, 'cache_limiter' => '']);
$_SESSION['a'] = new D;
session_unset();
echo "a\n"; echo "b\n";
$_SESSION['a'] = [new D];
session_destroy();
$_SESSION = [];
echo "a\n"; echo "b\n";
