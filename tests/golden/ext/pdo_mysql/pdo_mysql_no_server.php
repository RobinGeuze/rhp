<?php
// What pdo_mysql does without a server: its class, how it reads its data
// source and its options, and failures to connect.
function attempt(string $label, callable $f): void
{
    echo $label, ': ';
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo "\n";
        do {
            echo '  ', $e::class, ' ', var_export($e->getCode(), true), ': ', $e->getMessage(), "\n";
            if ($e instanceof PDOException) {
                echo '  ', json_encode($e->errorInfo), "\n";
            }
        } while ($e = $e->getPrevious());
    }
}

$rc = new ReflectionClass(Pdo\Mysql::class);
echo $rc->getParentClass()->getName(), $rc->isFinal() ? ' final' : '', "\n";
foreach ($rc->getReflectionConstants() as $c) {
    if ($c->getDeclaringClass() == $rc) {
        $own[$c->getName()] = $c->getValue();
    }
}
ksort($own);
echo json_encode($own, JSON_PRETTY_PRINT), "\n";
foreach ($rc->getMethods() as $m) {
    if ($m->class === $rc->getName()) {
        echo $m, "\n";
    }
}

foreach ([
    'refused' => 'mysql:host=127.0.0.1;port=1',
    'last host counts' => 'mysql:host=nowhere;host=127.0.0.1;port=1;dbname=a;;b',
    'no such socket' => 'mysql:unix_socket=/nonexistent/socket',
    'socket of another host' => 'mysql:host=127.0.0.1;port=1;unix_socket=/nonexistent/socket',
    'unknown charset' => 'mysql:host=127.0.0.1;port=1;charset=bogus',
    'nul in the source' => "mysql:host=127.0.0.1;port=1\0;charset=bogus",
    'persistent' => 'mysql:host=127.0.0.1;port=1',
] as $label => $dsn) {
    $options = $label === 'persistent' ? [PDO::ATTR_PERSISTENT => true] : [];
    attempt($label, fn() => new PDO($dsn, 'user', 'secret', $options));
}
$dsn = 'mysql:host=127.0.0.1;port=1';
attempt('connect', fn() => PDO::connect($dsn, 'user', 'secret'));
attempt('Pdo\Mysql', fn() => new Pdo\Mysql($dsn));
attempt('silent', fn() => new PDO($dsn, options: [PDO::ATTR_ERRMODE => PDO::ERRMODE_SILENT]));
attempt('another driver', fn() => new Pdo\Mysql('sqlite::memory:'));
attempt('another class', fn() => new Pdo\Sqlite($dsn));
attempt('init command', fn() => new PDO($dsn, options: [Pdo\Mysql::ATTR_INIT_COMMAND => new stdClass]));
attempt('buffered', fn() => new PDO($dsn, options: [Pdo\Mysql::ATTR_USE_BUFFERED_QUERY => []]));
attempt('certificate', fn() => new PDO($dsn, options: [Pdo\Mysql::ATTR_SSL_CA => '/nonexistent']));
$db = (new ReflectionClass(Pdo\Mysql::class))->newInstanceWithoutConstructor();
attempt('not constructed', fn() => $db->getWarningCount());
attempt('query', fn() => $db->query('select 1'));
ini_set('open_basedir', '/usr');
attempt('directory', fn() => new PDO($dsn, options: [Pdo\Mysql::ATTR_LOCAL_INFILE_DIRECTORY => '/nonexistent']));
