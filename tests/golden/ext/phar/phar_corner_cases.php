<?php
// Small points of ext/phar: the halt token in any case, damaged manifests,
// phar.readonly at run time, where buildFrom...() takes files from, and what
// var_dump() shows of a directory iterator.
$d = sys_get_temp_dir() . "/rhp_phar_corner_" . getmypid();
mkdir($d);
$d = realpath($d);
chdir($d);
register_shutdown_function(function () use ($d) {
    exec("rm -rf " . escapeshellarg($d));
});
ob_start(fn($s) => preg_replace(['~(object.*)#\d+~', '~string\(\d+\) "([^"]*)DIR~'], ['$1', 'string(N) "$1DIR'], str_replace($d, "DIR", $s)));
function t($n,$f){ try{ echo $n,": "; echo json_encode($f(),JSON_UNESCAPED_SLASHES),"\n"; }catch(Throwable $e){ echo get_class($e),": ",$e->getMessage(),"\n"; } }

t('mapPhar', fn() => Phar::mapPhar('a'));
function phar(string $stub, string $entry, int $count = 1): string {
    $m = pack('V', $count) . "\x11\x10" . pack('VVV', 0x10000, 0, 0) . $entry;
    $all = $stub . pack('V', strlen($m)) . $m . 'xyz';
    return $all . hash('sha1', $all, true) . pack('V', 2) . 'GBMB';
}
$entry = pack('V', 1) . 'a' . pack('VVVVVV', 3, 1000, 3, crc32('xyz'), 0644, 0);
foreach (["__halt_compiler(); ?>\r\n", "__HALT_compiler(); ?>\n", "__HALT_COMPILER(); ?>", "__HALT_COMPILER();\n?>\n", '__HALT_COMPILER();', "__HALT_COMPILER ();\n"] as $i => $stub) {
    file_put_contents("s$i.phar", phar("<?php $stub", $entry));
    t($stub, fn() => [count($p = new Phar("s$i.phar")), $p->getStub(), $p['a']->getContent()]);
}
foreach (['short' => 'abc', 'no name' => pack('V', 0) . str_repeat("\0", 30), 'long name' => pack('V', 999) . 'a' . str_repeat("\0", 24), 'long metadata' => substr($entry, 0, -4) . pack('V', 9), 'sizes' => pack('V', 1) . 'a' . pack('VVVVVV', 4, 0, 3, 0, 0644, 0)] as $n => $e) {
    file_put_contents("m$n.phar", phar('<?php __HALT_COMPILER(); ?>', $e));
    t($n, fn() => new Phar("m$n.phar"));
}
t('long path', fn() => new PharData('../' . str_repeat('x', PHP_MAXPATHLEN) . '.tar'));
foreach (['phar.readonly', 'phar.require_hash'] as $n) {
    t($n, fn() => [ini_set($n, '0'), ini_get($n), ini_set($n, '1'), ini_set($n, 'off'), ini_get($n)]);
}
mkdir('in'); mkdir('in/sub'); mkdir('inner');
file_put_contents('in/one', '1'); file_put_contents('in/sub/two.txt', '22'); file_put_contents('inner/x', 'x');
$list = function ($a) { ksort($a); return $a; };
t('directory', fn() => $list((new PharData('1.tar'))->buildFromDirectory("$d/in")));
t('relative', fn() => $list((new PharData('2.tar'))->buildFromDirectory('in/')));
t('pattern', fn() => (new PharData('3.tar'))->buildFromDirectory('in', '~txt$~'));
t('names', function () { $n = []; foreach (new RecursiveIteratorIterator(new PharData('2.tar')) as $f) { $n[] = $f->getFilename(); } return $n; });
symlink("$d/inner/x", 'in/link');
t('outside', fn() => (new PharData('4.tar'))->buildFromDirectory('in', '~link~'));
t('outside', fn() => (new PharData('4.tar'))->buildFromIterator(new ArrayIterator([new SplFileInfo('in/link')]), "$d/in"));
t('not a parent', fn() => (new PharData('4.tar'))->buildFromIterator(new ArrayIterator(["$d/inner/x"]), "$d/in"));
t('strings', fn() => (new PharData('5.tar'))->buildFromIterator(new ArrayIterator(["$d/in/one", "$d/in"]), "$d/in"));
unlink('in/link'); unlink('in/one');
var_dump(new RecursiveDirectoryIterator('in', FilesystemIterator::SKIP_DOTS));
foreach (new RecursiveIteratorIterator($it = new RecursiveDirectoryIterator('in', FilesystemIterator::SKIP_DOTS | FilesystemIterator::CURRENT_AS_SELF)) as $x) { print_r($x); }
print_r($it);
var_dump(new FilesystemIterator('inner'), new GlobIterator("$d/inner/*"), new GlobIterator("$d/none*"));
$p = new PharData('6.tar');
print_r($p);
var_dump($p->getPathname(), $p->getFilename());
$p['f'] = 'g';
print_r(new PharData('6.tar'));
