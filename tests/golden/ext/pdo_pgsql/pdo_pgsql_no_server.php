<?php
// What pdo_pgsql does before it has a connection. Every pgsql: string is one
// libpq refuses, and names a port nobody listens on besides.
function tr(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ' ', $e->getCode(), ': ', strtok($e->getMessage(), "\n"), "\n";
    }
}
const HERE = 'pgsql:host=127.0.0.1 port=1 ';
var_dump(extension_loaded('pdo_pgsql'), in_array('pgsql', PDO::getAvailableDrivers()), in_array('pgsql', pdo_drivers()));
tr(fn() => new PDO(HERE . 'nonsense'));
tr(fn() => new PDO(HERE . "application_name='x"));
tr(fn() => PDO::connect(HERE . 'nosuchoption=1'));
tr(fn() => new Pdo\Pgsql('sqlite::memory:'));
tr(fn() => new Pdo\Pgsql('nosuch:x'));
tr(fn() => Pdo\Pgsql::connect('sqlite::memory:'));
$r = new ReflectionClass('Pdo\Pgsql');
var_dump($r->getParentClass()->name, $r->isFinal(), $r->isCloneable());
foreach ($r->getReflectionConstants() as $c) {
    if ($c->getDeclaringClass()->name === $r->name) {
        echo $c;
    }
}
foreach ($r->getMethods() as $m) {
    if ($m->getDeclaringClass()->name === $r->name) {
        echo $m;
    }
}
$pdo = $r->newInstanceWithoutConstructor();
foreach (['escapeIdentifier' => ['x'], 'copyFromArray' => ['t', []], 'copyToArray' => ['t'], 'getNotify' => [], 'getPid' => [], 'lobCreate' => [],
    'lobOpen' => ['1'], 'lobUnlink' => ['1'], 'setNoticeCallback' => [null], 'quote' => ['x'], 'errorCode' => []] as $m => $args) {
    tr(fn() => $pdo->$m(...$args));
}
