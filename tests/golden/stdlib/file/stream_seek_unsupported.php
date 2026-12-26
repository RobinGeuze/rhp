<?php
// A stream that cannot seek: one warning, whoever tried.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out)); // no checkout path in the output

class Bare {
    public $context;
    function stream_open($p, $m, $o, &$op) {
        return true;
    }
    function stream_read($n) {
        return 'abc';
    }
    function stream_eof() {
        return false;
    }
}
class Refuse extends Bare {
    function stream_seek($o, $w) {
        return false;
    }
}
stream_wrapper_register('bare', 'Bare');
stream_wrapper_register('refuse', 'Refuse');
foreach (['bare', 'refuse'] as $w) {
    $f = fopen("$w://x", 'r+');
    foreach ([[100, SEEK_SET], [100, SEEK_SET], [1, SEEK_CUR], [-1, SEEK_CUR], [0, SEEK_END]] as [$o, $wh]) {
        echo "$w $o $wh\n";
        var_dump(fseek($f, $o, $wh));
    }
    var_dump(rewind($f));
    fread($f, 2);
    var_dump(rewind($f));
    var_dump(stream_get_contents($f, 2, 5));
    var_dump(file_get_contents("$w://x", false, null, 4, 3));
    var_dump(stream_copy_to_stream($f, fopen('php://memory', 'w'), 3, 9));
}
