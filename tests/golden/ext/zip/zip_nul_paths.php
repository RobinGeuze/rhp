<?php
// Empty paths and NUL bytes, conversions of the cancel callback's result, and
// the path in the open_basedir warning of extractTo().
$top = realpath(sys_get_temp_dir()) . '/rhp_golden_zip_nul_paths';
$err = function ($no, $msg) use ($top) { echo "[$no] ", preg_replace('/max: \d+, \d+ given/', 'max: N, N given', str_replace($top, 'TOP', $msg)), "\n"; return true; };
set_error_handler($err);
function t($n, $f) {
    echo "$n: ";
    try { echo json_encode($f(), JSON_UNESCAPED_SLASHES), "\n"; }
    catch (Throwable $e) { do { echo get_class($e), ': ', $e->getMessage(), "\n"; } while ($e = $e->getPrevious()); }
}
// (open_basedir keeps the end of the script from removing them)
foreach (['', '/p', '/w'] as $d) if (!is_dir($top . $d)) mkdir($top . $d);
touch("$top/p/xa.txt");
chdir($top);
t('statName closed', fn() => (new ZipArchive)->statName("a\0"));
t('statName closed 2', fn() => (new ZipArchive)->statName("a"));
$z = new ZipArchive; $z->openString();
foreach (['', 'p/', "p\0q", "\0p", './p', 'nodir'] as $d) t("pattern " . json_encode($d), fn() => $z->addPattern('/x/', $d));
t('pattern nul long', fn() => $z->addPattern('/x/', "p\0" . str_repeat('q', PHP_MAXPATHLEN)) === []);
foreach ([1.5, '1.5', '0x', 'x', null, 0.0] as $r) {
    $z = new ZipArchive; $z->openString(); $z->addFromString('a', 'b');
    $z->registerCancelCallback(fn() => $r);
    set_error_handler(function ($no, $msg) { throw new ErrorException($msg); });
    t('cancel ' . json_encode($r), fn() => is_string($z->closeString()));
    restore_error_handler();
}
$z = new ZipArchive; $z->openString(); $z->addFromString('d/', ''); $z->openString($z->closeString());
chdir("$top/w");
ini_set('open_basedir', "$top/w");
foreach (['../', '..', '../n', '../n/', '../n//'] as $p) t("extract $p", fn() => $z->extractTo($p));
