<?php
// The names of archives and entries PharData takes, and an entry that is
// written again.
umask(022);
$dir = sys_get_temp_dir() . '/rhp_phardata_names_' . getmypid();
mkdir($dir);
chdir($dir);

function attempt(string $label, callable $f): void {
    echo "-- $label: ";
    try {
        echo json_encode($f(), JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE), "\n";
    } catch (Throwable $e) {
        $m = str_replace(realpath('.') . '/', '', $e->getMessage());
        echo get_class($e), ': ', addcslashes($m, "\0..\37\177..\377"), "\n";
    }
}
function headers(string $file): string {
    $tar = file_get_contents($file);
    $list = [];
    for ($at = 0; $at < strlen($tar) && $tar[$at] !== "\0"; $at += 512 + (int) (ceil($size / 512) * 512)) {
        $size = octdec(substr($tar, $at + 124, 11));
        $list[] = rtrim(substr($tar, $at, 100), "\0") . ':' . $tar[$at + 156] . ':' . substr($tar, $at + 100, 7);
    }
    return implode(' ', $list);
}

mkdir('dir.d');
foreach (['noext', 'x.phar.tar', 'x.phar', 'nodir/x.tar', '.tar', 'a.', 'http://x/y.tar', 'dir.d', '', "a\0b.tar",
    'x.tar', 'y.tar/', 'z.tar.gz', 'x.tar/sub'] as $name) {
    attempt("new $name", function () use ($name) {
        $p = new PharData($name);
        $p['a'] = 'b';
        return [basename($p->getPath()), $p->isCompressed(), bin2hex(substr(file_get_contents($p->getPath()), 0, 2))];
    });
}

$base = new PharData('base.tar');
$base['a.txt'] = 'hello';
$base['d/b.txt'] = 'bbb';
$base->addEmptyDir('dd');
echo headers('base.tar'), "\n";
$names = ['../e', '/abs', '', '.', '..', 'a/../b', 'd/./e', 'd/..', '.phar/x', '.phar', '.pharx', 'a//b', 'a/', 'x\\y',
    "a\0b", 'a*b', 'a?b', "a\1b", "a\xffb", "\xc3\xa9", '/', '//', 'd', 'dd', 'a.txt', 'a.txt/', 'd/b.txt/x', '7'];
$n = 0;
foreach ($names as $name) {
    foreach ([
        'set' => function ($p) use ($name) { $p[$name] = 'c'; },
        'string' => fn($p) => $p->addFromString($name, 'c'),
        'file' => fn($p) => $p->addFile('base.tar', $name),
        'dir' => fn($p) => $p->addEmptyDir($name),
        'build' => fn($p) => $p->buildFromIterator(new ArrayIterator([$name => 'base.tar'])),
        'isset' => fn($p) => isset($p[$name]),
        'unset' => function ($p) use ($name) { unset($p[$name]); },
        'delete' => fn($p) => $p->delete($name),
    ] as $op => $f) {
        attempt("$op " . json_encode($name, JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE), function () use ($f, &$n) {
            $file = 'n' . ++$n . '.tar';
            copy('base.tar', $file);
            $p = new PharData($file);
            $r = $f($p);
            return [is_array($r) ? array_map('basename', $r) : $r, headers($file)];
        });
    }
}
foreach (['.', 'a//b', 'x\\y', 'none', 'a.txt', 'd', 'dd', '.phar'] as $name) {
    attempt("get $name", fn() => basename($base[$name]->getPathname()));
}

// An entry keeps its place when it is written again.
chmod('base.tar', 0751);
$base->addFile('base.tar', 'mode');
$base['res'] = fopen('base.tar', 'r');
$base['a.txt'] = 'changed';
echo headers('base.tar'), "\n";
attempt('stub', function () use ($base) { $base['.phar/stub.php'] = 'x'; });
attempt('alias', function () use ($base) { $base['.phar/alias.txt'] = 'x'; });
attempt('array', function () use ($base) { $base['arr'] = []; });
attempt('build from objects', fn() => $base->buildFromIterator(new ArrayIterator([new SplFileInfo('base.tar')])));
attempt('build from numbers', fn() => $base->buildFromIterator(new ArrayIterator(['k' => 5])));
attempt('no file', fn() => $base->addFile('nope'));
attempt('extract nothing', fn() => (new PharData('never.tar'))->extractTo('out'));

// A directory in the archive.
$sub = new PharData('base.tar/d');
foreach ($sub as $k => $v) {
    echo basename($k), ' ', $v->getContent(), ' ', count($sub), "\n";
}

foreach (glob('*.tar*') as $f) {
    unlink($f);
}
rmdir('dir.d');
chdir('/');
rmdir($dir);
