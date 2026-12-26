<?php
// exif_imagetype() keeps little of a large file; streams that cannot seek.
$tmp = tempnam(sys_get_temp_dir(), 'rhp');
ob_start(fn($s) => preg_replace('~ in \S+ on line \d+~', '', str_replace($tmp, 'TMP', $s)));
$fill = str_repeat(str_repeat('x', 1023) . "\n", 1024);
ini_set('memory_limit', '16M');
foreach ([['', ''], ["#define a_width 3\n", "\n#define a_height 4"], ["#define a_width 3\n", "\n #define a_height 4\n"], ['', "#define a_width 3\n#define a_height 4\n"]] as [$first, $last]) {
    $f = fopen($tmp, 'w');
    fwrite($f, $first);
    for ($i = 0; $i < 40; $i++) {
        fwrite($f, $fill);
    }
    fwrite($f, $last);
    fclose($f);
    var_dump(exif_imagetype($tmp));
}
ini_restore('memory_limit');
file_put_contents($tmp, 'abc');
var_dump(exif_imagetype($tmp));
unlink($tmp);
// A FIFO.
$read = function ($f, $data) use ($tmp) {
    shell_exec('mkfifo ' . escapeshellarg($tmp));
    shell_exec("(printf '$data' > " . escapeshellarg($tmp) . ') > /dev/null 2>&1 &');
    var_dump($f($tmp));
    unlink($tmp);
};
foreach (['GIF89a', '\0\0\0\030ftypheic\0\0\0\0', '\0\0\0\030ftypavif\0\0\0\0avifmif1', '\0\0\05\05', 'ab', 'RIFF1234WEBP', '#define a_width 3\n#define a_height 3\n'] as $data) {
    $read('exif_imagetype', $data);
}
$read('exif_read_data', 'GIF89a');
[$a, $b] = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0);
fwrite($a, 'GIF89a');
fclose($a);
var_dump(exif_read_data($b));
// The warnings come before the stream is closed.
class W {
    public $context;
    function stream_open() { return true; }
    function stream_read() { return ''; }
    function stream_eof() { return true; }
    function stream_close() { throw new Exception('close'); }
}
stream_wrapper_register('sw', 'W');
try {
    exif_read_data('sw://x');
} catch (Exception $e) {
    echo $e->getMessage(), "\n";
}
