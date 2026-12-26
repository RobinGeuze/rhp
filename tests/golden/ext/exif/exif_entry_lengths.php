<?php
ob_start(fn($s) => str_replace(__DIR__ . DIRECTORY_SEPARATOR, '', $s));
// Entry counts whose byte length does not fit an int.
function tiff(int $tag, int $type, int $count, int $offset = 8): string {
    return "II*\0" . pack('V', 8) . pack('v', 1) . pack('vvVV', $tag, $type, $count, $offset) . pack('V', 0);
}
$f = tempnam(sys_get_temp_dir(), 'exf');
foreach ([[0x010E, 2, 0x7FFFFFFF], [0x010E, 2, 0x80000000], [0x010E, 2, 0xFFFFFFFF], [0x0111, 4, 0x20000000], [0x0111, 4, 0x1FFFFFFF], [0x011A, 5, 0x10000000], [0x011A, 5, 0xFFFFFFFF], [0x0112, 3, 0x40000000], [0x9999, 77, 5]] as [$tag, $type, $n]) {
    printf("tag %04X type %d count %X\n", $tag, $type, $n);
    file_put_contents($f, tiff($tag, $type, $n));
    ob_start();
    $r = exif_read_data($f);
    echo preg_replace('/exf\w+/', 'FILE', ob_get_clean());
    var_dump(is_array($r) ? array_diff_key($r, ['FileName' => 1, 'FileDateTime' => 1]) : $r);
}
unlink($f);
var_dump(ini_set('exif.encode_unicode', "UTF-8,no\0pe"));
