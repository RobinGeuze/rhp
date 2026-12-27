<?php
// glob:// directories, a file object's stream and constructor.
$d = sys_get_temp_dir() . '/rhp_glob_' . getmypid();
mkdir($d); mkdir("$d/s1"); mkdir("$d/s2");
file_put_contents("$d/s1/a.txt", 'abc'); file_put_contents("$d/s2/b.txt", 'defgh');
$cut = fn($s) => is_string($s) ? str_replace($d, 'D', $s) : $s;
foreach (['DirectoryIterator' => "glob://$d/s*/*.txt", 'FilesystemIterator' => "glob://$d/s*/*.txt", 'GlobIterator' => "$d/s*/*.txt", 'RecursiveDirectoryIterator' => "glob://$d/*"] as $c => $p) {
    echo "== $c\n";
    $i = new $c($p);
    foreach ($i as $k => $f) {
        echo json_encode(array_map($cut, [$k, $i->getFilename(), $i->getPath(), $i->getPathname(), $f->getSize() < 6 ? $f->getSize() : 'dir', $f->isDir(), (string) $f]), JSON_UNESCAPED_SLASHES), "\n";
    }
    var_dump($i->valid(), $i->getPath(), $i->getPathname(), $i->getFilename());
    $i->rewind();
    var_dump($cut($i->getPath()));
}
chdir($d);
foreach (['GlobIterator', 'DirectoryIterator'] as $c) {
    foreach (new $c('glob://s*') as $f) { echo json_encode([$f->getFilename(), $f->getPath(), $f->getPathname()]), "\n"; }
    $i = new $c('glob://none*');
    var_dump($i->valid(), $i->getPath(), $i->getPathname());
}
var_dump(count(new GlobIterator('s*/*')));
var_dump((new GlobIterator('s1/*'))->getFilename());

function t(callable $f) { try { var_dump($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; } }
$o = new SplTempFileObject;
t(fn() => $o->__construct());
$o = new SplFileObject('s1/a.txt');
t(fn() => $o->__construct('s1/a.txt'));
$s = get_resources('stream');
var_dump(@fclose(end($s)), error_get_last()['message'], $o->fgets());

class Store { function __construct(public $s) {} function __serialize(): array { $this->s->removeAll($this->s); return []; } }
$s = new SplObjectStorage; $s[new Store($s)] = 'info'; $s[new stdClass] = 'x';
var_dump($s->serialize());
unset($o);
unlink("$d/s1/a.txt"); unlink("$d/s2/b.txt"); rmdir("$d/s1"); rmdir("$d/s2"); rmdir($d);
