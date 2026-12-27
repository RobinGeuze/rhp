<?php
// A numeric column name is an integer key, in querySingle() as in fetchArray().
$q = "select 5, 6 as '12', 7 as '-3', 8 as '007', 9 as ''";
$d = new SQLite3(':memory:');
$r = $d->querySingle($q, true);
var_dump($r, $r[12], $r === $d->query($q)->fetchArray(SQLITE3_ASSOC));
// A stream without data binds NULL; an empty string stays a blob.
$s = $d->prepare('select typeof(?1)');
$read = fopen('php://memory', 'w+');
fwrite($read, 'abc');
foreach ([fopen('php://memory', 'r'), $read, fopen('data:,x', 'r'), ''] as $v) {
    $s->bindValue(1, $v, SQLITE3_BLOB);
    var_dump($s->execute()->fetchArray(SQLITE3_NUM)[0]);
}
// What an authorizer throws is the previous of its own error.
$d->enableExceptions(true);
foreach ([fn() => throw new LogicException('boom', 4), fn() => 'x', fn() => 7] as $cb) {
    $d->setAuthorizer($cb);
    try {
        $r = $d->query('select 1');
    } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) {
            echo $e::class, '[', $e->getCode(), ']: ', $e->getMessage(), ' on line ', $e->getLine(), "\n";
        }
    }
}
