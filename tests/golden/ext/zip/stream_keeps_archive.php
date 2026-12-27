<?php
// The stream of an entry holds the archive: the last owner's close runs the
// archive's callbacks, when the stream goes and at the end of the request.
class Q { function __destruct() { echo "Q\n"; } }
$file = tempnam(sys_get_temp_dir(), 'zip');
register_shutdown_function(function () use ($file) { unlink($file); });
$z = new ZipArchive;
$z->open($file, ZipArchive::CREATE | ZipArchive::OVERWRITE);
$z->addFromString('a', str_repeat('b', 10));
$z->addFromString('c', 'd');
$z->close();
function open($file, $name) {
    $z = new ZipArchive;
    $z->open($file);
    $z->addFromString($name, 'x');
    $z->registerCancelCallback(static function () use ($name) {
        static $called = false;
        if (!$called) echo "cancel $name\n";
        $called = true;
        return 0;
    });
    return $z;
}
$z = open($file, 'n1'); $s = $z->getStream('a'); echo fread($s, 3), "\n";
unset($s); echo "stream gone\n"; $z = null; echo "archive gone\n";
$z = open($file, 'n2'); $s = $z->getStream('a'); $z = null; echo "object gone\n"; $s = null; echo "stream gone\n";
$z = open($file, 'n3'); $s = $z->getStream('a'); $z = null; echo "object gone\n"; fclose($s); echo "stream closed\n";
$z = open($file, 'n4'); $s = $z->getStream('a'); $z = null; echo "object gone\n";
$q = new Q;
