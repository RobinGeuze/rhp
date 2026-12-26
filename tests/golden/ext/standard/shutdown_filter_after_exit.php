<?php // an `exit` in a shutdown function ends the calls of filter() on close, not those of onClose()
class F extends php_user_filter {
    function filter($in, $out, &$c, bool $closing): int {
        while ($b = stream_bucket_make_writeable($in)) { $c += $b->datalen; stream_bucket_append($out, $b); }
        echo "filter {$this->params} ", var_export($closing, true), "\n";
        return PSFS_PASS_ON;
    }
    function onClose(): void { echo "onClose {$this->params}\n"; }
}
class D { function __destruct() { echo "destruct\n"; } }
stream_filter_register('f', 'F');
$a = fopen('php://memory', 'w'); stream_filter_append($a, 'f', STREAM_FILTER_WRITE, 1); fwrite($a, 'x');
$b = fopen('php://temp', 'w'); stream_filter_append($b, 'f', STREAM_FILTER_WRITE, 2);
$d = new D;
register_shutdown_function(function () { echo "shutdown\n"; exit(4); });
echo "end\n";
