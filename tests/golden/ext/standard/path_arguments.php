<?php
// A NUL in a file name is a ValueError; what an empty one is differs.
ob_start(fn($b) => str_replace(__DIR__ . '/', '', $b));
foreach (['unlink', 'rmdir', 'md5_file', 'sha1_file', 'opendir', 'dir', 'file', 'readfile', 'gzfile', 'readgzfile'] as $f) {
    foreach (["a\0b", ''] as $a) {
        echo $f, json_encode($a), ': ';
        try {
            var_dump($f($a));
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
foreach ([
    fn() => copy('', 'x'),
    fn() => copy(__FILE__, ''),
    fn() => copy("a\0b", 'x'),
    fn() => rename("a\0b", 'x'),
    fn() => rename('x', "a\0b"),
    fn() => gzopen("a\0b", 'r'),
    fn() => gzopen('', 'r'),
    fn() => hash_file('md5', "a\0b"),
    fn() => hash_file('nope', "a\0b"),
    fn() => hash_update_file(hash_init('md5'), "a\0b"),
    fn() => new SplFileInfo("a\0b"),
    fn() => new SplFileObject("a\0b"),
    fn() => new DirectoryIterator("a\0b"),
    fn() => new FilesystemIterator("a\0b"),
    fn() => new RecursiveDirectoryIterator("a\0b"),
    fn() => new GlobIterator("a\0b"),
] as $i => $f) {
    echo $i, ' ';
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
