<?php
// Archives in strings: openString() and closeString(), and what a callback of
// the close may do.
function t(string $what, callable $f) {
    try { $r = $f(); echo $what, ': '; var_dump($r); }
    catch (Throwable $e) { echo $what, ': ', get_class($e), ': ', $e->getMessage(), "\n"; }
}
$dir = sys_get_temp_dir() . '/rhp_golden_zip_string_' . getmypid();
mkdir($dir);
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; });
$z = new ZipArchive;
t('new', fn() => $z->openString());
var_dump($z->numFiles, $z->status, $z->filename, count($z));
t('closeString empty', fn() => $z->closeString());
t('new', fn() => $z->openString('', ZipArchive::CREATE));
t('add', fn() => $z->addFromString('a.txt', str_repeat('hello ', 100)));
t('add', fn() => $z->addFromString('b.txt', "b\0b"));
t('stat', fn() => $z->statName('b.txt')['size']);
t('dir', fn() => $z->addEmptyDir('d'));
$s = $z->closeString();
var_dump(is_string($s), substr($s, 0, 4) === "PK\3\4", $z->status, $z->numFiles);
$copy = $s;
t('open', fn() => $z->openString($s));
t('read', fn() => $z->getFromName('b.txt'));
t('add', fn() => $z->addFromString('c.txt', 'cc'));
t('rename', fn() => $z->renameName('b.txt', 'bb.txt'));
$st = $z->getStream('a.txt');
var_dump(fread($st, 11)); fclose($st);
$s2 = $z->closeString();
var_dump($s === $copy, $s2 !== $s);
t('open', fn() => $z->openString($s2));
for ($i = 0; $i < $z->numFiles; $i++) echo $z->getNameIndex($i), ' ', strlen($z->getFromIndex($i)), "\n";
t('unchanged', fn() => $z->closeString() === $s2);
t('open rdonly', fn() => $z->openString($s2, ZipArchive::RDONLY));
t('add rdonly', fn() => $z->addFromString('x', 'x'));
t('status', fn() => $z->getStatusString());
t('delete rdonly', fn() => $z->deleteIndex(0));
t('close', fn() => $z->close());
t('junk', fn() => $z->openString('not a zip'));
var_dump($z->status, $z->statusSys, $z->numFiles);
t('closed', fn() => $z->closeString());
t('excl', fn() => $z->openString($s2, ZipArchive::EXCL));
t('excl create', fn() => $z->openString($s2, ZipArchive::EXCL | ZipArchive::CREATE));
t('truncate', fn() => $z->openString($s2, ZipArchive::OVERWRITE));
var_dump($z->numFiles);
$z->addFromString('only', 'o');
$s3 = $z->closeString();
$z->openString($s3); var_dump($z->numFiles, $z->getNameIndex(0)); $z->close();
$f = "$dir/f.zip";
t('file', fn() => $z->open($f, ZipArchive::CREATE));
$z->addFromString('z', 'z');
t('closeString on file', fn() => $z->closeString());
var_dump(basename($z->filename), file_exists($f));
t('string over file', fn() => $z->openString($s3));
var_dump($z->filename, file_exists($f), $z->numFiles);
t('file over string', fn() => $z->open($f));
var_dump($z->getNameIndex(0)); $z->close();
// a cancelled close
$z->openString($s3); $z->addFromString('n', 'n'); $z->registerCancelCallback(fn() => 1);
t('cancelled', fn() => $z->closeString());
var_dump($z->status, $z->getStatusString());
// re-entrancy
foreach (['openString', 'closeString', 'close', 'count', 'getStatusString', 'numFiles', 'addFromString', 'open', 'addGlob', 'addFile', 'getStream', 'getFromName', 'registerCancelCallback', 'registerProgressCallback', 'unchangeAll'] as $m) {
    $z->openString($s3); $z->addFromString('n', 'nn');
    $done = false;
    $z->registerCancelCallback(function () use ($z, $m, &$done, $f) {
        if ($done) return 0; $done = true;
        t("  in $m", fn() => match ($m) {
            'numFiles' => $z->numFiles, 'addFromString' => $z->addFromString('q', 'q'), 'open' => $z->open($f),
            'addGlob' => $z->addGlob('*'), 'addFile' => $z->addFile(__FILE__), 'getStream' => $z->getStream('n'), 'getFromName' => $z->getFromName('only'),
            'registerCancelCallback' => $z->registerCancelCallback(fn() => 0), 'registerProgressCallback' => $z->registerProgressCallback(0.1, fn() => 0),
            default => $z->$m() });
        return 0;
    });
    $r = $z->closeString();
    t("after $m", fn() => is_string($r) && $z->openString($r) === true ? $z->numFiles : false);
    if ($z->status === 0) $z->close();
}
// exceptions
$z->openString($s3); $z->addFromString('n', 'nn');
$z->registerProgressCallback(0.1, function ($r) { static $n = 0; echo "progress ", $n++, "\n"; throw new Exception("p $r"); });
t('progress throws', fn() => $z->closeString());
t('then', fn() => $z->closeString());
$z->openString($s3); $z->addFromString('n', 'nn');
$z->registerCancelCallback(function () { throw new Exception("c"); });
t('cancel throws, openString', fn() => $z->openString($s2));
var_dump($z->numFiles);
$z->close();
$z->openString($s3); $z->addFromString('n', 'nn');
$z->registerCancelCallback(function () { throw new Exception("c2"); });
t('cancel throws, open', fn() => $z->open($f));
var_dump($z->numFiles, basename($z->filename));
$z->addFromString('n', 'nn'); $z->registerCancelCallback(fn() => []);
t('cancel array', fn() => $z->close());
$z->openString($s3); $z->addFromString('n', 'nn'); $z->registerCancelCallback(fn() => '1x');
t('cancel 1x', fn() => $z->close());
$z->openString($s3); $z->addFromString('n', 'nn'); $z->registerCancelCallback(fn() => null);
t('cancel null', fn() => $z->close());
set_error_handler(function ($n, $m) { throw new Exception("handler $m"); });
$z->openString($s3); $z->addFromString('n', 'nn'); $z->registerCancelCallback(fn() => 1);
t('handler throws', fn() => $z->openString($s2));
var_dump($z->numFiles);
restore_error_handler(); restore_error_handler();
// a stream keeps the archive
$z->openString($s2); $z->addFromString('late', 'late'); $st = $z->getStream('a.txt');
$z->registerProgressCallback(1.0, function ($r) { echo "late $r\n"; });
$z = null; echo "gone\n"; var_dump(fread($st, 5)); fclose($st); echo "closed\n";
unlink($f); rmdir($dir);
$z = new ZipArchive; $z->openString(); $z->addFromString('late', 'late');
$z->registerProgressCallback(1.0, function ($r) { echo "late $r\n"; });
