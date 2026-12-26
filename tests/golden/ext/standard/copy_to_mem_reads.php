<?php
// php_stream_copy_to_mem: with a length it reads on until it has that many
// bytes or the stream ends, and never further than asked for.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
$p = popen('head -c 60000 /dev/zero', 'r');
var_dump(strlen(stream_get_contents($p, 50000)), strlen(stream_get_contents($p, 50000)));
pclose($p);
$p = popen('printf a; sleep 0.2; printf b', 'r');
var_dump(stream_get_contents($p, 20));
pclose($p);
foreach (['/dev/urandom', '/dev/zero', 'file:///dev/zero', '/dev/null'] as $f) {
    foreach ([0, 16, 9000, 70000] as $n) {
        echo $f, ' ', $n, ': ', strlen(file_get_contents($f, false, null, 0, $n)), "\n";
    }
}
class Slow
{
    public $context;
    private $n = 0;
    function stream_open($path, $mode, $options, &$opened)
    {
        return true;
    }
    function stream_read($count)
    {
        echo "  read $count\n";
        return $this->n++ < 5 ? 'xy' : '';
    }
    function stream_eof()
    {
        return $this->n >= 5;
    }
    function stream_stat()
    {
        echo "  stat\n";
        return ['size' => 3];
    }
}
stream_wrapper_register('slow', 'Slow');
var_dump(stream_get_contents(fopen('slow://a', 'r'), 7));
var_dump(stream_get_contents(fopen('slow://a', 'r'), 40000));
var_dump(file_get_contents('slow://a', false, null, 0, 3));
// a directory: the size of the read that fails
$dir = sys_get_temp_dir();
file_get_contents($dir, false, null, 0, 4);
file_get_contents($dir, false, null, 0, 20000);
// a filtered read of a file takes little more memory than its result
$f = tempnam($dir, 'rhp');
$h = fopen($f, 'w');
ftruncate($h, 9 << 20);
fclose($h);
ini_set('memory_limit', '20M');
var_dump(strlen(file_get_contents("php://filter/read=string.toupper/resource=$f")));
unlink($f);
