<?php
// A stack operation inside a running handler is fatal; the handler's
// object, held only by the handler, is not destructed.
ini_set('display_errors', '0');
class Handler
{
    function __destruct() { echo "destructed\n"; }
    function __invoke($data) { ob_start('foo'); return $data; }
}
register_shutdown_function(function () {
    echo "shutdown\n", error_get_last()['message'], "\n";
    var_dump(ob_start());
});
ob_start(new Handler, 1);
echo "first";
echo "never";
