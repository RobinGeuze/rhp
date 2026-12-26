<?php
// These constructors and __clone() methods parse no arguments in php: they throw whatever they are given.
#[Attribute] class A {}
#[A] class Foo { public $p = 1; }
$at = (new ReflectionClass('Foo'))->getAttributes()[0];
$v = [1]; $r = &$v[0];
$db = new SQLite3(':memory:');
foreach ([
    $at,
    new Exception('e'),
    new ReflectionClass('Foo'),
    ReflectionReference::fromArrayElement($v, 0),
    Time\Duration::fromSeconds(1),
    WeakReference::create($db),
    (new DatePeriod(new DateTime('@0'), new DateInterval('P1D'), 1))->getIterator(),
    hash_init('md5'),
    $db->query('select 1'),
    Dom\HTMLDocument::createEmpty()->createElement('a'),
] as $o) {
    foreach ([[], [1, 2]] as $args) {
        foreach (['__construct', '__clone'] as $m) {
            try {
                $f = new ReflectionMethod($o, $m);
                var_dump($f->invoke($o, ...$args));
            } catch (Throwable $e) {
                echo get_class($o), "::$m ", get_class($e), ': ', $e->getMessage(), "\n";
            }
        }
    }
}
foreach (['Dom\Node', 'FiberError', 'InternalIterator', 'Time\Duration', 'HashContext', 'ReflectionReference', 'ReflectionAttribute', 'SQLite3Result', 'WeakReference', 'Io\Poll\Watcher'] as $c) {
    try {
        new $c(1, 2);
    } catch (Throwable $e) {
        echo $c, ' ', get_class($e), ': ', $e->getMessage(), "\n";
    }
}
