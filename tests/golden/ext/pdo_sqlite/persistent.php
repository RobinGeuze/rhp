<?php
// Persistent connections, and transactions that end with their object.
$f = tempnam(sys_get_temp_dir(), 'pdo');
$p = [PDO::ATTR_PERSISTENT => true];
$value = fn(PDO $db, string $sql) => $db->query($sql)->fetchColumn();
$a = new PDO("sqlite:$f", null, null, $p);
$a->exec('create table t(a)');
$a->exec('create temp table k(a)');
$b = new PDO("sqlite:$f", null, null, $p);
$b->exec('insert into k values(1)');
var_dump($value($a, 'select count(*) from k'));
$a->beginTransaction();
$a->exec('insert into t values(1)');
$a = null;
var_dump($b->inTransaction());
$b = null;
$a = new PDO("sqlite:$f", null, null, $p);
var_dump($a->inTransaction(), $value($a, 'select count(*) from k'), $value($a, 'select count(*) from t'));

// A connection forgets the functions, and takes no statement class.
@$a->sqliteCreateFunction('ff', fn() => 5);
var_dump($value($a, 'select ff()'));
$a = null;
$a = new PDO("sqlite:$f", null, null, $p);
foreach ([
    fn() => $a->query('select ff()'),
    fn() => $a->setAttribute(PDO::ATTR_STATEMENT_CLASS, ['PDOStatement']),
    fn() => new PDO('sqlite:/nonexistent/db', null, null, $p),
    fn() => new PDO('sqlite:/nonexistent/db', null, null, $p),
] as $call) {
    try {
        $call();
    } catch (PDOException $e) {
        echo $e->getMessage(), "\n";
    }
}
$a = null;

$n = new PDO("sqlite:$f");
$n->beginTransaction();
$n->exec('insert into t values(2)');
$n = null;
$n = new PDO("sqlite:$f");
var_dump($value($n, 'select count(*) from t'));

class Mine extends PDO
{
    public function __destruct()
    {
        echo 'rows: ', $this->query('select count(*) from t')->fetchColumn(), "\n";
    }
}
$m = new Mine("sqlite:$f", null, null, $p);
$m = null;
$m = new Mine("sqlite:$f");
unlink($f);
