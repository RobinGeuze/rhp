<?php
// What changes a plain file drops the cached url_stat() of a user wrapper,
// and copy() does not ask the cache.
class Back {
    public $context;
    public $h;
    static $calls = 0;
    static function path($p) { return substr($p, 6); }
    function url_stat($p, $f) { self::$calls++; return @stat(self::path($p)); }
    function stream_open($p, $m, $o, &$op) { return (bool)$this->h = fopen(self::path($p), $m); }
    function stream_read($n) { return fread($this->h, $n); }
    function stream_write($d) { return fwrite($this->h, $d); }
    function stream_eof() { return feof($this->h); }
    function stream_stat() { return fstat($this->h); }
}
stream_wrapper_register('bck', 'Back');
$dir = sys_get_temp_dir() . '/rhp_stat_cache';
@mkdir($dir);
chdir($dir);
function look($label) {
    $n = Back::$calls;
    $r = [file_exists('bck://x'), is_dir('bck://x'), is_file('bck://x')];
    echo $label, ' ', json_encode($r), ' url_stat ', Back::$calls - $n, "\n";
}
look('nothing');
file_put_contents('x', '1');
look('file_put_contents');
look('again');
unlink('x');
look('unlink');
mkdir('x');
look('mkdir');
rmdir('x');
look('rmdir');
touch('x');
look('touch');
touch('x');
look('touch again');
chmod('x', 0600);
look('chmod');
rename('x', 'y');
look('rename');
copy('y', 'x');
look('copy');
$h = fopen('x', 'w');
echo filesize('bck://x'), ' ';
fwrite($h, 'data');
echo filesize('bck://x'), "\n";
fclose($h);
clearstatcache();
var_dump(is_file('bck://x'));
$n = Back::$calls;
var_dump(copy('bck://x', 'z'), Back::$calls - $n, file_get_contents('z'));
array_map('unlink', ['x', 'y', 'z']);
// a directory whose place a file took
mkdir('d');
var_dump(is_dir('bck://d'));
rmdir('d');
file_put_contents('d', 'now a file');
var_dump(copy('bck://d', 'z'), file_get_contents('z'));
array_map('unlink', ['d', 'z']);
chdir('..');
rmdir($dir);
