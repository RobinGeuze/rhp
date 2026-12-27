<?php
// new Phar($file) opens the archive and checks its signature as loadPhar()
// does, with UnexpectedValueException; and what the object then tells.
$dir = realpath(sys_get_temp_dir()) . '/rhp_golden_phar_open_' . getmypid();
@mkdir($dir);
function build(?string $algo, int $type, string $alias = '', array $files = ['a.txt' => 'hello', 'sub/b.txt' => "bee\n"], int $api = 0x1100, string $meta = ''): string {
    $stub = "<?php __HALT_COMPILER(); ?>\r\n";
    $man = pack('V', count($files)) . pack('n', $api) . pack('V', $algo === null ? 0 : 0x10000) . pack('V', strlen($alias)) . $alias . pack('V', strlen($meta)) . $meta;
    foreach ($files as $n => $body) {
        $man .= pack('V', strlen($n)) . $n . pack('VVVVVV', strlen($body), 1700000000, strlen($body), crc32($body), 0644, 0);
    }
    $data = $stub . pack('V', strlen($man)) . $man . implode('', $files);
    return $algo === null ? $data : $data . hash($algo, $data, true) . pack('V', $type) . 'GBMB';
}
function say(callable $f): void {
    global $dir;
    try {
        $r = $f();
        $s = is_object($r) ? get_class($r) : var_export($r, true);
    } catch (Throwable $e) {
        $s = get_class($e) . ': ' . $e->getMessage();
    }
    echo str_replace($dir, '~', $s), "\n";
}
foreach (['md5' => 1, 'sha1' => 2, 'sha256' => 3, 'sha512' => 4] as $algo => $type) {
    $data = build($algo, $type);
    file_put_contents("$dir/ok_$algo.phar", $data);
    say(function () use ($dir, $algo) {
        $p = new Phar("$dir/ok_$algo.phar");
        echo json_encode($p->getSignature()), ' ', $p->getVersion(), ' ', count($p), "\n";
        return $p;
    });
    $data[strlen($data) - 9] = ~$data[strlen($data) - 9];
    file_put_contents("$dir/broken_$algo.phar", $data);
    say(fn() => new Phar("$dir/broken_$algo.phar"));
    file_put_contents("$dir/key_$algo.phar", build($algo, $type));
    file_put_contents("$dir/key_$algo.phar.pubkey", 'any');
    say(fn() => new Phar("$dir/key_$algo.phar"));
}
$ok = build('sha256', 3);
$n = 0;
$try = function (string $data) use ($dir, &$n) {
    $f = "$dir/t" . $n++ . '.phar';
    file_put_contents($f, $data);
    say(fn() => new Phar($f));
};
echo "-- signatures\n";
$try(build(null, 0));
$try(substr($ok, 0, -4) . 'XXXX');
$try(substr($ok, 0, -8) . pack('V', 9) . 'GBMB');
echo "-- manifests\n";
$try('no phar here at all');
$try("<?php __HALT_COMPILER(); ?>\r\n");
$try("<?php __HALT_COMPILER(); ?>\r\n" . pack('V', 5) . 'abcde');
$try(build('sha256', 3, '', []));
$try(build('sha256', 3, '', ['x' => 'y'], 0x0900));
echo "-- names\n";
say(fn() => new Phar("$dir/none.phar"));
say(fn() => new Phar("$dir/none.txt"));
say(fn() => new Phar("$dir/no/none.phar"));
say(fn() => new Phar('http://example.org/x.phar'));
say(fn() => new Phar("a\0b.phar"));
say(fn() => new Phar(''));
say(fn() => Phar::loadPhar("a\0b"));
say(fn() => Phar::loadPhar("$dir/none.phar"));
foreach (['x.phar', 'x.phar.gz', 'x.txt', 'x', '.phar', 'x.phar.tar', 'x.pharmy', '/nope/x.phar'] as $f) {
    echo $f, ' ', json_encode([Phar::isValidPharFilename($f), Phar::isValidPharFilename($f, false), PharData::isValidPharFilename($f, false)]), "\n";
}
echo "-- the object\n";
file_put_contents("$dir/o.phar", build('sha1', 2, 'my.alias', ['a.txt' => 'hello', 'sub/b.txt' => "bee\n", 'z' => ''], 0x1100, serialize(['k' => 1])));
$p = new Phar("$dir/o.phar");
say(fn() => $p->getAlias());
say(fn() => $p->getPath());
say(fn() => $p->getMetadata());
say(fn() => $p->hasMetadata());
say(fn() => $p->isCompressed());
say(fn() => $p->isFileFormat(Phar::PHAR));
say(fn() => $p->isFileFormat(Phar::TAR));
say(fn() => $p->isFileFormat(9));
say(fn() => $p->isWritable());
say(fn() => $p->getStub());
say(fn() => isset($p['a.txt']));
say(fn() => isset($p['nope']));
say(fn() => $p['nope']);
say(fn() => $p['a.txt']->getContent());
say(fn() => $p['a.txt']->getCRC32());
say(fn() => $p['a.txt']->getCompressedSize());
say(fn() => $p['a.txt']->isCompressed());
say(fn() => $p['a.txt']->isCompressed(5));
say(fn() => $p['a.txt']->getPharFlags());
say(fn() => $p['sub']->getContent());
say(fn() => $p['sub']->getCRC32());
say(fn() => $p->__construct("$dir/o.phar"));
foreach ($p as $k => $f) {
    echo str_replace($dir, '~', $k), ' ', get_class($f), ' ', $f->getFilename(), ' ', json_encode($f->isDir()), "\n";
}
foreach (new RecursiveIteratorIterator($p) as $f) {
    echo str_replace($dir, '~', $f->getPathname()), ' ', $f->getSize(), "\n";
}
foreach (new Phar("$dir/o.phar/sub") as $f) {
    echo $f->getFilename(), "\n";
}
echo "-- PharFileInfo\n";
say(fn() => (new PharFileInfo("phar://$dir/o.phar/sub/b.txt"))->getContent());
say(fn() => new PharFileInfo("$dir/o.phar"));
say(fn() => new PharFileInfo("a\0b"));
say(fn() => new PharFileInfo("phar://$dir/broken_md5.phar/a.txt"));
say(fn() => new PharFileInfo("phar://$dir/o.phar/nope"));
unset($p, $f);
echo "-- whole-file compression\n";
file_put_contents("$dir/c.phar.gz", gzencode(build('sha256', 3)));
say(function () use ($dir) {
    $p = new Phar("$dir/c.phar.gz");
    return [$p->isCompressed() === Phar::GZ, $p['a.txt']->getContent()];
});
array_map('unlink', glob("$dir/*"));
rmdir($dir);
