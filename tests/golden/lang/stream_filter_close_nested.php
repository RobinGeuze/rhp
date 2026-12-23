<?php
// A filtered stream released while another one closes is closed right after.
class F extends php_user_filter
{
    public function filter($in, $out, &$consumed, bool $closing): int
    {
        while ($b = stream_bucket_make_writeable($in)) { $consumed += $b->datalen; stream_bucket_append($out, $b); }
        return PSFS_PASS_ON;
    }
    public function onClose(): void
    {
        echo "close {$this->params}\n";
        if ($this->params === 'a') { $t = $GLOBALS['b']; unset($GLOBALS['b']); }
    }
}
class D { function __destruct() { echo "destructed\n"; } }
stream_filter_register('f', 'F');
function op($p) { $h = fopen('php://memory', 'w+'); stream_filter_append($h, 'f', STREAM_FILTER_WRITE, $p); return $h; }
$a = op('a'); $b = op('b'); $c = op('c');
$a = null; echo "1\n"; $i = 0; while ($i < 5) { $i++; } echo "2\n";
$d = new D; $a = op('a'); $b = op('b');
$a = null; echo "3\n"; $i = 0; while ($i < 5) { $i++; } echo "4\n";
$d = null; echo "5\n";
