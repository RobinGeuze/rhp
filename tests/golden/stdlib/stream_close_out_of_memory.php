<?php
// Once a call that the closing resource list makes ran out of memory, no other
// one runs: each stream's first call is a fatal error of its own (not shown:
// its text has the file's path).
ini_set('display_errors', '0');
ini_set('log_errors', '0');
class F extends php_user_filter {
    public function onClose(): void {
        echo "close {$this->filtername}\n";
        if ($this->filtername === 'f.2') { ini_set('memory_limit', '4M'); str_repeat('a', 10 * 1024 * 1024 - 64); }
    }
    public function filter($in, $out, &$consumed, bool $closing): int {
        while ($b = stream_bucket_make_writeable($in)) { $consumed += $b->datalen; stream_bucket_append($out, $b); }
        return PSFS_PASS_ON;
    }
}
class W {
    public $context;
    function stream_open($path, $mode, $options, &$opened) { return true; }
    function stream_write($d) { return strlen($d); }
    function stream_flush() { echo "flush\n"; return true; }
    function stream_close() { echo "close\n"; }
}
stream_filter_register('f.*', 'F');
stream_wrapper_register('ww', 'W');
$s = [];
foreach ([3, 1, 2, 4] as $i) {
    $s[] = $u = fopen("ww://$i", 'w');
    fwrite($u, 'x');
    $s[] = $f = fopen('php://memory', 'w+');
    stream_filter_append($f, "f.$i", STREAM_FILTER_WRITE);
}
