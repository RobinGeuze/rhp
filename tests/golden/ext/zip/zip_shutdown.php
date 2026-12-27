<?php
// Callbacks that throw while request shutdown destroys the archives: a user
// exception handler takes the exception and the close goes on; what the handler
// throws ends the shutdown, and nothing is said about the close.
class D { function __destruct() { echo "D\n"; } }
function archive($name, $cancel) {
    $z = new ZipArchive;
    $z->openString();
    $z->addFromString($name, $name);
    $z->registerCancelCallback($cancel);
    return $z;
}
function thrower() { echo "cancel?\n"; throw new Exception('no'); }
set_exception_handler(function ($e) {
    echo 'handler: ', get_class($e), ': ', $e->getMessage(), "\n";
    static $n = 0;
    if (++$n == 3) {
        ini_set('display_errors', '0'); // (its trace has the path)
        throw new Exception('from the handler');
    }
});
set_error_handler(function ($no, $msg) { echo "[$no] $msg\n"; });
$d = archive('d', fn() => [new D]);
$c = archive('c', fn() => [new D]);
$b = archive('b', fn() => 1);
$a = archive('a', 'thrower');
$s = archive('s', fn() => 0);
echo "end\n";
