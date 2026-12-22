<?php
// Columns without a declared property are dynamic properties of the user's
// class, deprecated as anywhere else.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
class Plain { public $a; }
#[AllowDynamicProperties] class Dyn {}
final readonly class Ro {}
class Magic { public function __set($n, $v) { echo "__set($n)\n"; } }
$db = new PDO('sqlite::memory:');
foreach (['Plain', 'Dyn', 'Magic', 'stdClass', 'Ro'] as $class) {
    echo "== $class\n";
    try {
        var_dump($db->query('select 1 a, 2 b')->fetchAll(PDO::FETCH_CLASS, $class));
        var_dump($db->query('select 1 a, 2 b')->fetchObject($class));
        $q = $db->query('select 1 a, 2 b');
        $q->setFetchMode(PDO::FETCH_INTO, new $class());
        foreach ($q as $row) {
            var_dump($row);
        }
    } catch (Error $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
set_error_handler(fn($no, $msg) => throw new ErrorException($msg));
try {
    $db->query('select 1 a, 2 b, 3 c')->fetchAll(PDO::FETCH_CLASS, 'Plain');
} catch (ErrorException $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
// Every column is tried, but only the first type error is raised.
class Typed { public int $a; public string $b; public int $c; }
restore_error_handler();
restore_error_handler();
try {
    $db->query("select 'x' a, 'y' b, 'z' c")->fetchAll(PDO::FETCH_CLASS, 'Typed');
} catch (Error $e) {
    for (; $e; $e = $e->getPrevious()) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
