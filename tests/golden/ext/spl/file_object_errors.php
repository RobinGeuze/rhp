<?php
// What the SPL file classes throw when a file or directory cannot be opened,
// without and with error_include_args.
$tests = [
    fn() => new SplFileObject('/nope', 'r'),
    fn() => new SplFileObject('/nope', 'zz', true),
    fn() => new SplFileObject(''),
    fn() => new SplFileObject('nosuch://q'),
    fn() => new SplFileObject('/tmp'),
    fn() => (new SplFileInfo('/nope'))->openFile('r'),
    fn() => (new SplFileInfo('/nope'))->openFile(),
    fn() => new DirectoryIterator('/nope'),
    fn() => new FilesystemIterator('/nope', 0),
    fn() => new RecursiveDirectoryIterator('/nope'),
    fn() => new DirectoryIterator(''),
    fn() => new GlobIterator(''),
    fn() => (new SplFileInfo('/nope'))->getLinkTarget(),
    fn() => (new SplFileInfo(__FILE__))->getLinkTarget() === false,
    fn() => (new SplFileInfo('/nope'))->getSize(),
];
foreach ([0, 1] as $inc) {
    ini_set('error_include_args', $inc);
    foreach ($tests as $i => $f) {
        try {
            $f();
            echo "$i none\n";
        } catch (Throwable $e) {
            echo $i, ' ', get_class($e), ': ', str_replace(__FILE__, '~', $e->getMessage()), "\n";
        }
    }
}
$d = new DirectoryIterator('/');
try {
    $d->__construct('/');
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
class F extends SplFileObject {
    function __construct($f, $m) {
        echo "own $m\n";
        parent::__construct($f, $m);
    }
}
$i = new SplFileInfo(__FILE__);
$i->setFileClass('F');
echo get_class($i->openFile('r')), "\n";
class T extends ArrayObject {
    public int $n = 1;
}
try {
    (new T)->__unserialize([0, [], ['n' => 'x'], null]);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
