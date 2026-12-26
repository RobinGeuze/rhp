<?php
// Smaller points of the file functions, as php 8.6 has them.
ob_start(fn ($out) => str_replace([__DIR__ . '/', sys_get_temp_dir()], ['', 'TMP'], $out));
$dir = sys_get_temp_dir() . '/rhp_file_edges';
@mkdir($dir);
chdir($dir);
function t($label, $f) {
    echo "== $label\n";
    try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
file_put_contents('t', "abcdef");
echo "-- SplFileObject's \$context\n";
foreach ([1, true, 'x', [], fopen('t', 'r')] as $c) {
    t(get_debug_type($c), fn () => get_class(new SplFileObject('t', 'r', false, $c)));
    t('openFile', fn () => get_class((new SplFileInfo('t'))->openFile('r', false, $c)));
}
t('null', fn () => get_class(new SplFileObject('t', 'r', false, null)));
t('fopen', fn () => fopen('t', 'r', false, fopen('t', 'r')));

echo "-- a zlib stream cannot be truncated\n";
file_put_contents('t.gz', gzencode('abcdef'));
foreach (['t' => 'r', 't.gz' => 'r', 'new.gz' => 'w'] as $f => $m) {
    t("$f $m", fn () => ftruncate(fopen("compress.zlib://$f", $m), 1));
    t("$f $m", fn () => (new SplFileObject("compress.zlib://$f", $m))->ftruncate(1));
}
$bz = fopen('compress.bzip2://t.bz2', 'w');
fwrite($bz, 'abcdef');
fclose($bz);
t('bzip2', fn () => ftruncate(fopen('compress.bzip2://t.bz2', 'r'), 1));
t('php://input', fn () => ftruncate(fopen('php://input', 'r'), 1));
t('php://memory', fn () => (new SplFileObject('php://memory', 'w+'))->ftruncate(1));
class Cut {
    public $context;
    function stream_open($p, $m, $o, &$op) { return true; }
    function stream_truncate($n) { echo "cut $n\n"; return 'x'; }
    function url_stat($p, $f) { return []; }
}
stream_wrapper_register('cut', 'Cut');
t('user', fn () => ftruncate(fopen('cut://x', 'r+'), 1));
t('user', fn () => (new SplFileObject('cut://x', 'r+'))->ftruncate(1));
echo "-- a zlib stream can be locked\n";
t('lock', fn () => file_put_contents('compress.zlib://l.gz', "one\n", LOCK_EX));
t('append', fn () => file_put_contents('compress.zlib://l.gz', "one\n", FILE_APPEND | LOCK_EX));
t('append', fn () => file_put_contents('compress.zlib://l.gz', "two\n", FILE_APPEND | LOCK_EX));
t('contents', fn () => file_get_contents('compress.zlib://l.gz'));
t('no directory', fn () => file_put_contents('compress.zlib://no/l.gz', "two\n", FILE_APPEND | LOCK_EX));

echo "-- mkdir() of a path that is too long\n";
t('recursive', fn () => mkdir(str_repeat('d/', 3000) . 'e', 0777, true));
t('nothing made', fn () => is_dir('d'));

echo "-- lchown() names chown()\n";
foreach (['chown', 'chgrp', 'lchown', 'lchgrp'] as $fn) {
    t($fn, fn () => $fn('php://memory', 1));
}
echo "-- scandir() warns before its exception\n";
$ex = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Exception]]);
t('scandir', fn () => scandir('nope', 0, $ex));

echo "-- file_put_contents()\n";
t('directory handle', fn () => file_put_contents('o', opendir('.')));
class Bad { function __toString(): string { echo "toString\n"; throw new Exception('x'); } }
t('array', fn () => file_put_contents('o', ['a', new Bad, 'b', new Bad, 'c']));
t('contents', fn () => file_get_contents('o'));
foreach (scandir('.') as $f) if ($f[0] != '.') unlink($f);
chdir('..');
rmdir($dir);
