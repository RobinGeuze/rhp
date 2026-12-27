<?php
// Z_PARAM_CLASS takes a string or a Stringable object only.
set_error_handler(fn($n, $m) => print("[$n] $m\n"));
spl_autoload_register(function ($c) { echo "<load $c>"; });
class It extends ArrayIterator {}
class Info extends SplFileInfo {}
class Name { function __construct(private $n) {} function __toString() { return $this->n; } }
$f = new SplFileInfo('x/y');
$o = new ArrayObject([1]);
$calls = [
    '__construct' => fn($c) => (new ArrayObject([], 0, $c))->getIteratorClass(),
    'setIteratorClass' => function ($c) use ($o) { $o->setIteratorClass($c); return $o->getIteratorClass(); },
    'setFileClass' => fn($c) => $f->setFileClass($c),
    'setInfoClass' => fn($c) => $f->setInfoClass($c),
    'getFileInfo' => fn($c) => get_class($f->getFileInfo($c)),
    'getPathInfo' => fn($c) => get_class($f->getPathInfo($c)),
];
foreach ($calls as $name => $call) {
    foreach ([null, 5, true, 1.5, [], new stdClass, new Name('It'), new Name('Info'), '', "A\0b"] as $c) {
        echo $name, ' ', is_object($c) ? get_class($c) : json_encode($c), ': ';
        try { echo json_encode($call($c)), "\n"; } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    }
}
try { clone new GlobIterator(__DIR__ . '/*.none'); } catch (Error $e) { echo $e->getMessage(), "\n"; }
