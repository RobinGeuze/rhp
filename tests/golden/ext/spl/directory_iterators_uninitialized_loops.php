<?php
// A loop over a directory iterator whose constructor did not run has no
// element; its methods throw.
class D extends DirectoryIterator { function __construct() {} }
class F extends FilesystemIterator { function __construct() {} }
class R extends RecursiveDirectoryIterator { function __construct() {} }
class G extends GlobIterator { function __construct() {} }
foreach (['D', 'F', 'R', 'G'] as $c) {
    $o = new $c;
    foreach ($o as $k => $v) { echo "element\n"; }
    var_dump(iterator_count($o), iterator_to_array($o));
    try { foreach ($o as &$v) {} } catch (Error $e) { echo $e->getMessage(), "\n"; }
    try { var_dump($o->valid()); } catch (Error $e) { echo $e->getMessage(), "\n"; }
}
