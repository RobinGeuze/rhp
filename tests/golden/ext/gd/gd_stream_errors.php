<?php
// Images read from and written to streams that are empty, filtered, large or
// fail.
$tmp = tempnam(sys_get_temp_dir(), 'rhp');
ob_start(fn($s) => preg_replace('~ in \S+ on line \d+~', '', str_replace([$tmp, dirname($tmp)], ['TMP', 'DIR'], $s)));
class W {
    public $context;
    static $mode = '', $data = '';
    private $n = 0;
    function stream_open() { return true; }
    function stream_stat() { return []; }
    function stream_read($n) { $r = substr(self::$data, $this->n, $n); $this->n += strlen($r); return $r; }
    function stream_eof() { return $this->n >= strlen(self::$data); }
    function stream_write($d) {
        if ($this->n++ == 1 && self::$mode === 'throw') {
            throw new Exception('write');
        }
        return self::$mode === 'zero' ? 0 : strlen($d);
    }
    function stream_flush() { return true; }
    function stream_close() { echo "close\n"; }
}
stream_wrapper_register('sw', 'W');
function t($f, ...$a) {
    echo "-- $f\n";
    try {
        $r = $f(...$a);
        var_dump($r instanceof GdImage ? imagesx($r) : $r);
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
$load = ['imagecreatefrompng', 'imagecreatefromgif', 'imagecreatefromjpeg', 'imagecreatefromxbm'];
foreach (['data:,', 'php://memory', 'sw://x', $tmp, 'data:,abc', "php://filter/read=string.toupper/resource=$tmp", '/dev/null'] as $file) {
    echo "== $file\n";
    foreach ($load as $f) {
        t($f, $file);
    }
}
$im = imagecreatetruecolor(300, 300);
for ($i = 0; $i < 90000; $i++) {
    imagesetpixel($im, $i % 300, intdiv($i, 300), crc32((string) $i) & 0xffffff);
}
imagepng($im, $tmp);
t('imagecreatefrompng', $tmp);
file_put_contents($tmp, str_rot13(file_get_contents($tmp)));
t('imagecreatefrompng', "php://filter/read=string.rot13/resource=$tmp");
foreach ([0, 1] as $handler) {
    if ($handler) {
        set_error_handler(function ($no, $m) {
            echo "handler: $m\n";
        });
    }
    foreach (['zero', 'throw'] as W::$mode) {
        t('imagejpeg', $im, 'sw://x');
        t('imagepng', $im, 'sw://x');
    }
}
restore_error_handler();
t('imagexbm', $im, STDIN);
t('imagexbm', $im, []);
// A large file: only what is needed is read.
$f = fopen($tmp, 'w');
fwrite($f, "\x89PNG\r\n\x1a\n");
ftruncate($f, 200 << 20);
fclose($f);
ini_set('memory_limit', '32M');
t('imagecreatefrompng', $tmp);
t('imagecreatefromgif', $tmp);
t('exif_imagetype', $tmp);
ini_restore('memory_limit');
unlink($tmp);
