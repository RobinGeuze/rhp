<?php
// Uninitialized SPL file objects: ReflectionMethod does not look a method up
// on the object, so the method itself reports the state.
error_reporting(E_ALL & ~E_DEPRECATED);
foreach (['SplFileObject', 'SplTempFileObject', 'GlobIterator', 'DirectoryIterator'] as $c) {
    $o = (new ReflectionClass($c))->newInstanceWithoutConstructor();
    foreach (['rewind', 'valid', 'key', 'current', 'next', 'count', 'eof', 'fgets', 'ftell', 'getFlags', 'getMaxLineLen', 'hasChildren', 'getChildren', 'getCsvControl', 'getPath', 'getPathname', '__toString'] as $m) {
        if (!method_exists($c, $m)) { continue; }
        foreach (['direct' => fn() => $o->$m(), 'reflected' => fn() => (new ReflectionMethod($c, $m))->invoke($o)] as $how => $f) {
            try { echo "$c::$m $how: ", json_encode($f()), "\n"; } catch (Throwable $e) { echo "$c::$m $how: ", get_class($e), ': ', $e->getMessage(), "\n"; }
        }
    }
}
