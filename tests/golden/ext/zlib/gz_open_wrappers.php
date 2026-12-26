<?php
// gzopen, gzfile, readgzfile and bzopen open their file through the stream
// wrappers and read and write its descriptor; a mode with '+' is refused.
set_error_handler(function (int $no, string $msg): bool {
    echo "  [$no] $msg\n";
    return true;
});

class FileWrapper
{
    public $context;
    private $f;
    public static bool $cast = true;

    public function stream_open(string $path, string $mode, int $options, ?string &$opened): bool
    {
        echo "  open $path $mode\n";
        $f = @fopen(substr($path, strlen('my://')), $mode);
        $this->f = $f;
        return $f !== false;
    }
    public function stream_cast(int $as)
    {
        echo "  cast\n";
        return self::$cast ? $this->f : false;
    }
    public function stream_read(int $n): string { echo "  read\n"; return fread($this->f, $n); }
    public function stream_write(string $s): int { echo "  write\n"; return fwrite($this->f, $s); }
    public function stream_eof(): bool { return feof($this->f); }
    public function stream_stat() { return fstat($this->f); }
    public function stream_close(): void { echo "  close\n"; }
}
stream_wrapper_register('my', FileWrapper::class);

$dir = sys_get_temp_dir() . '/rhp_gz_wrappers_' . bin2hex(random_bytes(6));
mkdir($dir);
$cwd = getcwd();
chdir($dir);
file_put_contents('a.gz', gzencode("one\ntwo\n"));
file_put_contents('a.bz2', bzcompress("one\ntwo\n"));
file_put_contents('plain', "p1\np2");
$gz = 'data:application/x;base64,' . base64_encode(gzencode("q\nr"));
$bz = 'data:application/x;base64,' . base64_encode(bzcompress("q\nr"));

echo "== gz read\n";
$names = ['a.gz', 'plain', 'my://a.gz', $gz, "compress.zlib://$gz", 'zlib:a.gz', 'COMPRESS.ZLIB://a.gz',
    'compress.bzip2://a.bz2', 'missing', 'my://missing', 'php://memory', 'nosuch://x', 'glob://x', 'phar://x.phar/y', '.'];
foreach ($names as $name) {
    echo '-- ', substr($name, 0, 30), "\n";
    echo json_encode(gzfile($name)), "\n";
    var_dump(readgzfile($name));
    $f = gzopen($name, 'r');
    if ($f && $name !== '.') {
        var_dump(gzgets($f), gzread($f, 100), gzeof($f), gzrewind($f), gzread($f, 3), gztell($f), gzclose($f));
    }
}
echo "== gz write\n";
foreach (['w', 'wb9', 'a', 'x', 'c', 'x+', 'w+', 'r+', 'z', 'w1h'] as $mode) {
    echo "-- $mode\n";
    foreach (['o1', 'compress.zlib://o2', 'my://o3'] as $name) {
        if ($f = gzopen($name, $mode)) {
            var_dump(gzwrite($f, "data\n"), gzclose($f));
        }
    }
    if ($f = fopen('compress.zlib://o4', $mode)) {
        var_dump(fwrite($f, "data\n"), fclose($f));
    }
    foreach (['o1', 'o2', 'o3', 'o4'] as $name) {
        echo $name, ' ', file_exists($name) ? json_encode(gzfile($name)) . ' ' . filesize($name) : '-', "\n";
    }
}
var_dump(@fopen('compress.zlib://new.gz', 'x+'), file_exists('new.gz'));
var_dump(gzopen('php://output', 'w'));
echo "== the zlib level\n";
foreach ([1, 9, '9', 'nine', []] as $level) {
    $context = stream_context_create(['zlib' => ['level' => $level]]);
    var_dump(file_put_contents('compress.zlib://l', str_repeat('abc', 1000) . md5('x'), 0, $context));
    var_dump(filesize('l'), strlen(file_get_contents('compress.zlib://l')));
}
echo "== bz read\n";
foreach (['a.bz2', 'my://a.bz2', $bz, "compress.bzip2://$bz", 'missing', 'my://missing', 'nosuch://x', 'plain'] as $name) {
    echo '-- ', substr($name, 0, 30), "\n";
    if ($f = bzopen($name, 'r')) {
        var_dump(bzread($f, 100), bzerrstr($f), feof($f), bzclose($f));
    }
}
var_dump(file_exists('compress.bzip2://a.bz2'), file_get_contents('compress.bzip2://a.bz2'));
echo "== bz write\n";
foreach (['b1', 'compress.bzip2://b2', 'my://b3', './none/x'] as $name) {
    if ($f = bzopen($name, 'w')) {
        var_dump(bzwrite($f, "data\n"), bzerrstr($f), bzclose($f));
    }
}
$f = fopen('compress.bzip2://b4', 'w');
var_dump(fwrite($f, "data\n"));
unset($f);
$f = bzopen('b6', 'w');
var_dump(bzwrite($f, "data\n"), bzread($f), bzerrstr($f), bzclose($f), filesize('b6'));
foreach (['b1', 'b2', 'b3', 'b4'] as $name) {
    echo $name, ' ', file_exists($name) ? md5_file($name) : '-', "\n";
}
echo "== bz on a stream\n";
foreach ([['w', 'w'], ['r', 'r'], ['r', 'w'], ['w', 'r'], ['w+', 'w'], ['ab', 'w'], ['rb', 'r']] as [$mode, $bzMode]) {
    $h = fopen('b5', $mode);
    echo "-- $mode $bzMode\n";
    if ($f = bzopen($h, $bzMode)) {
        var_dump($bzMode === 'w' ? bzwrite($f, 'zz') : bzread($f));
        bzclose($f);
    }
    var_dump(is_resource($h));
}
FileWrapper::$cast = false;
var_dump(gzfile('my://a.gz'), bzopen('my://a.bz2', 'r'));
array_map(unlink(...), glob('*'));
chdir($cwd);
rmdir($dir);
