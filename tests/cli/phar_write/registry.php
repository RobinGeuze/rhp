<?php
// Archives that are open already, names that are odd, and Phar while
// phar:// is another's.
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_registry_' . getmypid();
mkdir($d);
chdir($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace($d, 'DIR', $s));
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
function t(string $what, callable $f): void {
    echo "$what: ";
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
foreach (['q.phar', 'q.phar.tar', 'q.phar.zip', 'q.tar', 'q.zip'] as $name) {
    echo "== $name\n";
    $class = str_contains($name, 'phar') ? 'Phar' : 'PharData';
    $p = new $class($name);
    $p['x'] = 'y';
    t('first alias', fn() => Phar::loadPhar($name, "one.$name"));
    t('second alias', fn() => Phar::loadPhar($name, "two.$name"));
}
echo "== a directory\n";
mkdir('dir.phar');
t('loadPhar', fn() => Phar::loadPhar('dir.phar'));
t('unlinkArchive', fn() => Phar::unlinkArchive('dir.phar'));
t('no name', fn() => Phar::loadPhar(''));
echo "== the stub of a zip archive, compressed\n";
foreach ([Phar::GZ, Phar::BZ2] as $comp) {
    $p = new Phar("$comp.phar.zip");
    $p['a'] = 'a';
    $p->setStub('<?php echo "stub\n"; __HALT_COMPILER();');
    $p->compressFiles($comp);
    t('getStub', fn() => $p->getStub());
    include "$comp.phar.zip";
}
echo "== a name with a NUL\n";
$name = "a\0b";
$entry = pack('V', 3) . $name . pack('VVVVVV', 1, 1, 1, crc32('x'), 0666, 0);
$manifest = pack('V', 1) . pack('n', 0x1100) . pack('VVV', 0x10000, 0, 0) . $entry;
$phar = "<?php __HALT_COMPILER(); ?>\r\n" . pack('V', strlen($manifest)) . $manifest . 'x';
file_put_contents('nul.phar', $phar . md5($phar, true) . pack('V', 1) . 'GBMB');
$p = new Phar('nul.phar');
t('count', fn() => count($p));
t('foreach', function () use ($p) { foreach ($p as $file) { echo $file->getFilename(), "\n"; } });
t('recursive', function () use ($p) { foreach (new RecursiveIteratorIterator($p) as $file) { echo $file->getFilename(), "\n"; } });
echo "== without the wrapper\n";
$p = new Phar('w.phar');
$p['a'] = '1';
$p->startBuffering();
stream_wrapper_unregister('phar');
t('canWrite', fn() => Phar::canWrite());
t('running', fn() => Phar::running());
t('isValidPharFilename', fn() => Phar::isValidPharFilename('w.phar'));
t('count', fn() => count($p));
t('addFromString', fn() => $p->addFromString('b', '2'));
t('new', fn() => new Phar('w.phar'));
t('file_exists', fn() => file_exists("phar://$d/w.phar/a"));
class Other { public $context; function url_stat($path, $flags) { return false; } }
stream_wrapper_register('phar', 'Other');
t('canWrite', fn() => Phar::canWrite());
t('loadPhar', fn() => Phar::loadPhar("$d/w.phar"));
stream_wrapper_restore('phar');
t('stopBuffering', fn() => $p->stopBuffering());
t('count', fn() => count(new Phar('w.phar')));
t('entry', fn() => file_get_contents("phar://$d/w.phar/b"));
