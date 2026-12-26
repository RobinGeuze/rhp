<?php
// Writing archives through Phar's and PharData's methods, in each of the three
// formats.
error_reporting(-1);
umask(022);
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_write_' . getmypid();
mkdir($d);
chdir($d);
register_shutdown_function(function () use ($d) { exec('chmod -R u+w ' . escapeshellarg($d) . '; rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace($d, 'DIR', $s));
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
function t($n, $f) {
    try {
        $r = $f();
        echo $n, ': ', is_string($r) ? $r : json_encode($r, JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE), "\n";
    } catch (Throwable $e) {
        echo $n, ': ', get_class($e), ': ', $e->getMessage(), "\n";
    }
}
// (an archive has the time of its entries in it, so what a compressed one
// weighs varies)
function h($f) { clearstatcache(); return !is_file($f) ? 'none' : (preg_match('/(gz|bz2)$/', $f) ? 'there' : filesize($f)); }
mkdir('src/sub/deep', 0777, true); file_put_contents('src/a.php', '<?php echo "a\n";'); file_put_contents('src/sub/b.txt', str_repeat('beta ', 500)); file_put_contents('src/sub/deep/c.bin', random(5000)); file_put_contents('src/empty', '');
chmod('src/a.php', 0755); chmod('src/sub/b.txt', 0600); symlink('sub/b.txt', 'src/ln');
foreach (['src/a.php', 'src/sub/b.txt', 'src/sub/deep/c.bin', 'src/empty'] as $i => $f) touch($f, 1000000000 + $i);
function random($n) { mt_srand(5); $s = ''; while ($n--) $s .= chr(mt_rand(0, 255)); return $s; }
$key = openssl_pkey_new(['private_key_bits' => 2048]);
openssl_pkey_export($key, $pem);
foreach (['x.phar', 'x.phar.tar', 'x.phar.zip'] as $name) {
    echo "=== $name\n";
    $p = new Phar($name, 0, 'al.phar');
    t('build', fn() => count($p->buildFromDirectory('src')));
    t('f', fn() => h($name));
    t('build re', fn() => $p->buildFromDirectory("$d/src", '/\.php$/'));
    t('f', fn() => h($name));
    t('iter', fn() => $p->buildFromIterator(new ArrayIterator(['i/x' => "$d/src/a.php", 'i/y' => fopen("$d/src/sub/b.txt", 'r')])));
    t('f', fn() => h($name));
    t('iter base', fn() => $p->buildFromIterator(new ArrayIterator(["$d/src/a.php", "$d/src/empty"]), "$d/src"));
    t('f', fn() => h($name));
    t('iter bad', fn() => $p->buildFromIterator(new ArrayIterator(['q' => 5])));
    t('iter bad', fn() => $p->buildFromIterator(new ArrayIterator(['q' => '/nope'])));
    t('iter bad', fn() => $p->buildFromIterator(new ArrayIterator(["$d/src/a.php"]), '/other'));
    t('iter bad', fn() => $p->buildFromIterator(new ArrayIterator(["$d/src/a.php"])));
    t('f', fn() => h($name));
    t('str', fn() => $p->addFromString('s/t/r.txt', "str\n"));
    t('empty', fn() => $p->addEmptyDir('e1/e2'));
    t('empty', fn() => $p->addEmptyDir('/e3/'));
    t('empty', fn() => $p->addEmptyDir(''));
    t('empty', fn() => $p->addEmptyDir('.phar'));
    t('empty', fn() => $p->addEmptyDir('/'));  t('empty', fn() => $p->addEmptyDir('a.php'));
    t('addFile', fn() => $p->addFile('src/a.php'));
    t('addFile', fn() => $p->addFile('src/a.php', '/lead/x.php'));
    t('addFile', fn() => $p->addFile('nope'));
    t('f', fn() => h($name));
    t('alias', fn() => [$p->getAlias(), $p->setAlias('other.phar'), $p->getAlias()]);
    t('f', fn() => h($name));
    t('alias', fn() => $p->setAlias('a/b'));
    t('alias', fn() => $p->setAlias(''));
    t('stub', fn() => $p->setStub("#!/usr/bin/env php\n<?php echo 'hi'; __HALT_COMPILER(); ?>  trailing"));
    t('stub', fn() => $p->getStub());
    t('f', fn() => h($name));
    t('stub', fn() => $p->setStub('no halt')); $fp = fopen('stub.txt', 'w+'); fwrite($fp, '<?php __halt_compiler(); more'); rewind($fp);
    t('stub', fn() => $p->setStub($fp));
    t('f', fn() => h($name)); rewind($fp);
    t('stub', fn() => $p->setStub($fp, 10)); rewind($fp);
    t('stub', fn() => $p->setStub($fp, 25));
    t('stub', fn() => $p->getStub());
    t('def', fn() => $p->setDefaultStub('a.php'));
    t('f', fn() => h($name));
    t('def', fn() => $p->setDefaultStub('a.php', 'web.php'));
    t('f', fn() => h($name));
    t('def', fn() => $p->setDefaultStub());
    t('meta', fn() => $p->setMetadata(['a' => 1, 'o' => new ArrayObject([1])]));
    t('f', fn() => h($name));
    t('meta', fn() => $p['a.php']->setMetadata('filemeta'));
    t('f', fn() => h($name));
    t('meta', fn() => $p->setMetadata(fn() => 1));
    t('meta', fn() => $p['a.php']->setMetadata(fn() => 1));
    t('del', fn() => [$p['a.php']->delMetadata(), $p->delMetadata(), $p->delMetadata(), $p->hasMetadata()]);
    t('f', fn() => h($name));
    foreach ([Phar::MD5, Phar::SHA1, Phar::SHA256, Phar::SHA512, Phar::OPENSSL, Phar::OPENSSL_SHA256, Phar::OPENSSL_SHA512, 99] as $alg) { t("sig $alg", fn() => $p->setSignatureAlgorithm($alg, $pem)); t('sig', fn() => [$p->getSignature()['hash_type'], strlen($p->getSignature()['hash'])]); t('f', fn() => h($name)); }
    t('sig', fn() => $p->setSignatureAlgorithm(Phar::OPENSSL, 'bad key'));
    t('sig', fn() => $p->setSignatureAlgorithm(Phar::OPENSSL));
    t('f', fn() => h($name));
    t('sig', fn() => $p->setSignatureAlgorithm(Phar::SHA256));
    t('chmod', fn() => [$p['a.php']->chmod(0600), decoct($p['a.php']->getPerms())]);
    t('f', fn() => h($name));
    foreach ([Phar::GZ, Phar::BZ2] as $c) { t("cf $c", fn() => $p->compressFiles($c)); t('f', fn() => h($name)); t('sizes', function () use ($name) { $o = []; foreach (new RecursiveIteratorIterator(new Phar($name)) as $f) $o[basename($f)] = [$f->getFilename(), $f->getSize(), $f->getCompressedSize(), $f->isCompressed(), $f->isCRCChecked() && !str_ends_with($name, 'tar') ? $f->getCRC32() : null, $f->getPharFlags()]; ksort($o); return $o; }); t('one', fn() => $p['a.php']->compress($c)); t('un', fn() => $p['a.php']->decompress()); t('f', fn() => h($name)); t('df', fn() => $p->decompressFiles()); t('f', fn() => h($name)); }
    foreach (['compress' => [Phar::GZ], 'convertToData' => [Phar::TAR], 'convertToExecutable' => [Phar::PHAR, Phar::GZ, 'conv.phar.gz']] as $m => $a) t($m, fn() => [$q = $p->$m(...$a), $q->getPath(), h($q->getPath()), $q->isCompressed(), count($q), $q->isFileFormat(Phar::TAR), get_class($q)]);
    t('comp ext', fn() => h($p->compress(Phar::BZ2, 'my.phar.bz2')->getPath()));
    t('decomp', fn() => h($p->decompress('plain.phar')->getPath())); 
    foreach ([[Phar::ZIP], [Phar::TAR, Phar::BZ2], [Phar::ZIP, Phar::GZ], [Phar::PHAR], [77], [Phar::TAR, 5]] as $a) { t('data', fn() => h($p->convertToData(...$a, ...(count($a) == 1 ? [] : [])) ->getPath())); }
    t('copy', fn() => $p->copy('a.php', 'copied/a.php'));
    t('copy', fn() => $p->copy('a.php', 'copied/a.php'));
    t('copy', fn() => $p->copy('zz', 'q'));
    t('copy', fn() => $p->copy('a.php', '.phar/x'));
    t('f', fn() => h($name));
    t('del', fn() => $p->delete('a.php'));
    t('del', fn() => $p->delete('a.php'));
    t('f', fn() => h($name)); unset($p['i/x']); unset($p['none']);
    t('f', fn() => h($name));
    t('off', fn() => $p['.phar/stub.php'] = 'x');
    t('off', fn() => $p['.phar/x'] = 'x');
    t('off', fn() => $p[''] = 'x');
    t('off', fn() => $p['res'] = fopen('src/a.php', 'r'));
    t('off', fn() => $p['../up'] = 'u');
    t('off', fn() => $p['a//b'] = 'u');
    t('off', fn() => $p["a\nb"] = 'u');
    t('off', fn() => $p['q?x'] = 'u');
    t('f', fn() => h($name));
    $p->startBuffering(); $p['buf'] = 'b';
    t('f', fn() => h($name)); $p['buf2'] = 'b';
    t('buf', fn() => [$p->isBuffering(), $p->getModified()]); $p->stopBuffering();
    t('f', fn() => h($name));
    t('list', function () use ($name) { $o = []; foreach (new RecursiveIteratorIterator(new Phar($name), RecursiveIteratorIterator::SELF_FIRST) as $k => $f) $o[] = basename($k) . ($f->isDir() ? '/' : ''); sort($o); return implode(' ', $o); });
    unset($p); gc_collect_cycles();
    t('reopen', fn() => [count($q = new Phar($name)), $q->getAlias(), $q->getSignature()['hash_type'] ?? null, $q->getVersion()]);
}
// with files of a known time, an archive is the same bytes each time
class Dated extends SplFileInfo { public function getMTime(): int { return parent::getMTime() + 1; } }
// (the phar format takes the time of writing for each entry instead)
$start = time();
function fixed(string $file): string {
    global $start;
    $data = file_get_contents($file);
    if ($file !== 'f.phar') { return md5($data); }
    [1 => $flag] = unpack('V', substr($data, -8));
    $algo = [1 => 'md5', 2 => 'sha1', 3 => 'sha256', 4 => 'sha512'][$flag];
    $end = strlen($data) - 8 - strlen(hash($algo, '', true));
    $signed = substr($data, 0, $end);
    $valid = hash($algo, $signed, true) === substr($data, $end, -8);
    // Debian's php writes 0 instead (reproducible archives).
    foreach (['a.php', 'empty', 'sub/b.txt', 'sub/deep/c.bin'] as $f) {
        $at = strpos($signed, pack('V', strlen($f)) . $f) + 4 + strlen($f) + 4;
        [1 => $t] = unpack('V', substr($signed, $at, 4));
        if ($t === 0 || $t >= $start && $t <= time()) { $signed = substr_replace($signed, 'time', $at, 4); }
    }
    return "$algo " . ($valid ? 'valid ' : 'INVALID ') . md5($signed);
}
$files = [];
foreach (['a.php', 'empty', 'sub/b.txt', 'sub/deep/c.bin'] as $f) { $files[] = new Dated("$d/src/$f"); }
foreach (['f.phar', 'f.tar', 'f.zip'] as $name) {
    $p = $name === 'f.phar' ? new Phar($name) : new PharData($name);
    $p->startBuffering();
    $p->buildFromIterator(new ArrayIterator($files), "$d/src");
    if ($name === 'f.phar') { $p->setStub('<?php __HALT_COMPILER();'); }
    $p->stopBuffering();
    t($name, fn() => fixed($name));
    if ($name === 'f.phar') {
        $p->setMetadata([1, 'x' => null]);
        $p['a.php']->setMetadata('of a file');
        t('metadata', fn() => fixed($name));
        foreach ([Phar::MD5, Phar::SHA1, Phar::SHA256, Phar::SHA512] as $alg) { $p->setSignatureAlgorithm($alg); t('signed', fn() => fixed($name)); }
    }
    if ($name !== 'f.tar') { foreach ([Phar::GZ, Phar::BZ2] as $c) { $p->compressFiles($c); t('packed', fn() => fixed($name)); } }
}
