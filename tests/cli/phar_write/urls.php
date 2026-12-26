<?php
// Changing archives through phar://, reading them meanwhile, and archives that
// can not be written.
error_reporting(-1);
umask(022);
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_write_urls_' . getmypid();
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
foreach (['x.phar', 'x.phar.tar', 'x.phar.zip', 'd.tar', 'd.zip', 'd.tar.gz', 'd.tar.bz2'] as $name) {
    echo "=== $name\n"; $u = "phar://$d/$name";
    $data = $name[0] === 'd';
    t('new by url', fn() => file_put_contents("$u/first", 'one'));
    t('f', fn() => h($name));
    if (!is_file($name)) { $q = $data ? new PharData($name) : new Phar($name); $q['first'] = 'one'; unset($q); }
    t('put', fn() => file_put_contents("$u/dir/two.txt", 'two'));
    t('f', fn() => h($name));
    t('append', fn() => file_put_contents("$u/dir/two.txt", '+more', FILE_APPEND));
    t('get', fn() => file_get_contents("$u/dir/two.txt"));
    t('f', fn() => h($name));
    foreach (['r', 'r+', 'w', 'w+', 'a', 'a+', 'x', 'x+', 'c', 'c+', 'rb+'] as $m) t("mode $m", function () use ($u, $m, $name, $d) {
        $f = fopen("$u/m.txt", $m); if (!$f) return false; $r = [ftell($f), fwrite($f, "abc$m"), ftell($f), fseek($f, 1), fread($f, 3), fseek($f, -2, SEEK_END), fgets($f), feof($f), fflush($f), h("$d/$name"), fseek($f, 100), fseek($f, -1, SEEK_CUR), ftruncate($f, 2), rewind($f), stream_get_contents($f), fstat($f)['size'], decoct(fstat($f)['mode']), fclose($f)]; return $r; });
    t('f', fn() => h($name));
    t('missing', fn() => fopen("$u/nope", 'r'));
    t('dirw', fn() => fopen("$u/dir", 'w'));
    t('magic', fn() => fopen("$u/.phar/x", 'w'));
    t('root', fn() => fopen("$u/", 'w'));
    t('root', fn() => fopen($u, 'r'));
    t('two writers', function () use ($u) { $a = fopen("$u/w1", 'w'); $b = fopen("$u/w2", 'w'); fwrite($a, 'A'); fwrite($b, 'B'); fwrite($a, 'A2'); $c = fopen("$u/w1", 'w'); $e = fopen("$u/w1", 'r'); return [(bool) $c, (bool) $e, $e ? stream_get_contents($e) : 0, fclose($a), fclose($b)]; });
    t('f', fn() => h($name));
    t('unlink open', function () use ($u) { $a = fopen("$u/w1", 'r'); $r = unlink("$u/w1"); fclose($a); return [$r, unlink("$u/w1"), unlink("$u/w1"), unlink("$u/nope"), unlink("$u/dir")]; });
    t('f', fn() => h($name));
    t('rename', fn() => [rename("$u/w2", "$u/dir/w3"), file_get_contents("$u/dir/w3"), file_exists("$u/w2")]);
    t('f', fn() => h($name));
    t('rename', fn() => rename("$u/nope", "$u/n2"));
    t('rename dir', fn() => rename("$u/dir", "$u/dir2"));
    t('f', fn() => h($name));
    t('ls', fn() => scandir("$u/dir2"));
    t('ren out', fn() => rename("$u/first", "$d/first"));
    t('ren in', fn() => rename("$u/first", "phar://$d/other.tar/first"));
    t('mkdir', fn() => [mkdir("$u/a/b", 0700, true), mkdir("$u/m1"), mkdir("$u/m1"), mkdir("$u/first"), mkdir("$u/.phar"), is_dir("$u/m1"), is_dir("$u/a"), decoct(fileperms("$u/a/b"))]);
    t('f', fn() => h($name));
    t('rmdir', fn() => [rmdir("$u/m1"), rmdir("$u/dir2"), rmdir("$u/nope"), rmdir("$u/first"), rmdir("$u/a"), rmdir("$u/a/b"), is_dir("$u/a")]);
    t('f', fn() => h($name));
    t('ls', fn() => scandir("$u/"));
    t('glob', fn() => glob("$u/*"));
    t('stat', fn() => [stat("$u/first")['size'], decoct(stat("$u/first")['mode'])]);
    t('touch', fn() => touch("$u/first"));
    t('chmod', fn() => chmod("$u/first", 0600));
    t('copy', fn() => [copy("$u/first", "$u/cp"), copy("$u/first", "$d/cp"), copy("$d/cp", "$u/cp2")]);
    t('f', fn() => h($name));
    if (!str_contains($name, 'tar')) { $c = stream_context_create(['phar' => ['compress' => Phar::GZ, 'metadata' => ['k' => 1]]]); t('ctx', fn() => file_put_contents("$u/gz", str_repeat('z', 100), 0, $c)); t('f', fn() => h($name));
    t('bz', fn() => file_put_contents("$u/bz", str_repeat('z', 100), 0, stream_context_create(['phar' => ['compress' => Phar::BZ2]])));
    t('badctx', fn() => file_put_contents("$u/bad", 'x', 0, stream_context_create(['phar' => ['compress' => 5]])));
    }
    $p = $data ? new PharData($name) : new Phar($name);
    if (!str_contains($name, 'tar')) t('info', fn() => [$p['gz']->isCompressed(), $p['gz']->getMetadata(), $p['bz']->isCompressed(), $p['bz']->getContent() === str_repeat('z', 100)]);
    t('openFile', function () use ($p) { $f = $p['first']->openFile('w'); $f->fwrite('via spl'); unset($f); return $p['first']->getContent(); });
    t('openFile a', function () use ($p) { $f = $p['first']->openFile('a'); $f->fwrite('+'); return 1; });
    t('f', fn() => h($name));
    t('g', fn() => file_get_contents("$u/first"));
    $p->startBuffering();
    t('buffered', fn() => [file_put_contents("$u/late", 'late'), file_get_contents("$u/late"), h($name)]); $p->stopBuffering();
    t('f', fn() => h($name));
    if (!$data) { ini_set('phar.readonly', 1); t('ro', fn() => file_put_contents("$u/ro", 'x')); t('ro', fn() => unlink("$u/first")); t('ro', fn() => rename("$u/first", "$u/q")); t('ro', fn() => mkdir("$u/q")); t('ro', fn() => rmdir("$u/dir2")); t('ro', fn() => $p['x'] = 1); t('ro', fn() => $p['first']->chmod(0600)); t('ro', fn() => fopen("$u/first", 'r+')); ini_set('phar.readonly', 0); t('ro set', fn() => ini_get('phar.readonly')); t('new', fn() => new Phar('fresh.phar')); }
    $before = h($name); mkdir('ro'); 
    copy($name, "ro/$name"); chmod("ro/$name", 0444); chmod('ro', 0555); $before = h("ro/$name");
    t('ro file', function () use ($name, $data) { $q = $data ? new PharData("ro/$name") : new Phar("ro/$name"); $r = [$q->isWritable()]; try { $q['z'] = 'z'; } catch (Exception $e) { $r[] = get_class($e) . $e->getMessage(); } return $r; });
    t('intact', fn() => h("ro/$name") === $before);
    t('ro url', fn() => file_put_contents("phar://$d/ro/$name/zz", 'x'));
    t('intact', fn() => h("ro/$name") === $before); chmod('ro', 0755); exec('rm -rf ro');
    unset($p);
    t('unlinkArchive', fn() => [Phar::unlinkArchive("$d/$name"), is_file($name)]);
}
t('mount', function () use ($d) { file_put_contents('ext.txt', 'external'); mkdir('extd'); file_put_contents('extd/in', 'IN'); $p = new Phar('m.phar'); $p['a'] = 'a'; $p->mount('mnt.txt', "$d/ext.txt"); $p->mount('md', "$d/extd"); $u = "phar://$d/m.phar"; return [file_get_contents("$u/mnt.txt"), file_get_contents("$u/md/in"), is_dir("$u/md"), scandir("$u/md"), scandir("$u/"), count($p), file_put_contents("$u/mnt.txt", 'changed'), file_get_contents('ext.txt'), $p['mnt.txt']->getContent()]; });
t('mount', function () use ($d) { $p = new PharData('m.tar'); $p['a'] = 'a'; $p->mount('mnt.txt', "$d/ext.txt"); return [count($p), file_get_contents("phar://$d/m.tar/mnt.txt")]; });
t('mount', fn() => Phar::mount('x', '/nope'));
t('mount', fn() => Phar::mount("phar://$d/m.phar/.phar/x", "$d/ext.txt"));
t('mount', fn() => Phar::mount("phar://$d/m.phar/a", "$d/ext.txt"));
t('mount', fn() => Phar::mount("phar://$d/m.phar/new", "$d/nope"));
t('mount', fn() => Phar::mount("phar://$d/none.phar/new", "$d/ext.txt"));
