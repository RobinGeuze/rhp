<?php
// Without output the headers are sent at shutdown, before the autoloaders go.
spl_autoload_register(function ($c) {
    file_put_contents("php://stderr", "load $c\n");
    eval("class $c { static function x() {} }");
});
header_register_callback(function () {
    A::x();
    file_put_contents("php://stderr", "callback\n");
});
