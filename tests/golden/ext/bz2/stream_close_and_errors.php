<?php
// The error state belongs to the stream, however it was opened, and bz2 and zip streams never close well.
$t = tempnam(sys_get_temp_dir(), 'bz');
file_put_contents($t, 'not bzip2');
foreach ([fopen("compress.bzip2://$t", 'r'), fopen("COMPRESS.BZIP2://$t", 'rb'), bzopen($t, 'r')] as $b) {
    var_dump(bzerrno($b), fread($b, 5), bzerror($b), fwrite($b, 'x'), bzerrstr($b), fflush($b), fclose($b));
    try {
        bzerrno($b);
    } catch (TypeError $e) {
        echo $e->getMessage(), "\n";
    }
}
file_put_contents($t, bzcompress('one two'));
$f = fopen($t, 'r');
$b = bzopen($f, 'r');
var_dump(bzread($b, 3), bzerrno($b), bzread($b, 100), bzerrno($b), feof($b), bzclose($b), is_resource($f));
$b = fopen("compress.bzip2://$t", 'w');
var_dump(fwrite($b, 'abc'), bzflush($b), fread($b, 1), bzerrstr($b), bzclose($b));
var_dump(copy(__FILE__, "compress.bzip2://$t"), filesize($t) > 10, file_put_contents("compress.zlib://$t", 'z'));
foreach ([fn() => bzopen('', 'r'), fn() => bzopen("a\0b", 'r'), fn() => bzread($b), fn() => bzread(1, -1), fn() => bzopen(1, 'r')] as $f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
unlink($t);
$z = new ZipArchive;
$z->open($t, ZipArchive::CREATE);
$z->addFromString('a', 'data');
$z->close();
$z->open($t);
var_dump(fclose($z->getStream('a')), fclose(fopen("zip://$t#a", 'r')));
$z->close();
unlink($t);
