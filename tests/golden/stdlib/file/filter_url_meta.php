<?php
// stream_get_meta_data() of php://filter: the wrapper and uri are its own.
set_error_handler(function ($n, $m) { echo "  $n: $m\n"; return true; });
$dir = sys_get_temp_dir() . '/rhp-filter-url-meta-' . getmypid();
mkdir($dir);
chdir($dir);
$p = 'f.txt';
file_put_contents($p, "ab\ncd\n");
foreach (["php://filter/read=string.toupper/resource=$p", 'php://filter/resource=data:,x'] as $u) {
    $f = fopen($u, 'r');
    $m = stream_get_meta_data($f);
    var_dump($m['wrapper_type'], $m['stream_type'], $m['mode'], $m['uri']);
}
// compress.zlib:// over it
file_put_contents($p, gzencode("zipped\n"));
$f = fopen("compress.zlib://php://filter/resource=$p", 'r');
var_dump($f ? fgets($f) : $f);
$f = fopen("compress.zlib://php://filter/read=string.toupper/resource=$p", 'r');
var_dump($f ? fgets($f) : $f);
// a write-only gz stream has no line
$g = gzopen($p, 'w');
var_dump(stream_get_line($g, 10, "\n"));
unlink($p);
chdir('/');
rmdir($dir);
