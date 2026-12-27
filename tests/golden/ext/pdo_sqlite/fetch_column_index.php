<?php
// A column index is a C int wherever it is given.
function t($n, $f) {
    echo "$n: ";
    try {
        echo json_encode($f()), "\n";
    } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) {
            echo $e::class, ': ', $e->getMessage(), "\n";
        }
    }
}
$d = new Pdo\Sqlite('sqlite::memory:');
$q = "select 1 a, 'x' b union all select 2, 'y'";
foreach ([1, 2 ** 32, 2 ** 32 + 1, PHP_INT_MAX, 5] as $n) {
    foreach ([0, PDO::FETCH_GROUP, PDO::FETCH_UNIQUE] as $g) {
        t("fetchAll $n $g", fn() => $d->query($q)->fetchAll(PDO::FETCH_COLUMN | $g, $n));
    }
    t("setFetchMode $n", function () use ($d, $q, $n) {
        $s = $d->query($q);
        $s->setFetchMode(PDO::FETCH_COLUMN, $n);
        return $s->fetch();
    });
}
// Internal classes.
t('Closure', fn() => $d->query($q)->fetchAll(PDO::FETCH_CLASS | PDO::FETCH_PROPS_LATE, 'Closure'));
t('PDORow', fn() => $d->query($q)->fetchAll(PDO::FETCH_CLASS, 'PDORow', [1]));
// openBlob()'s $dbname.
set_error_handler(function ($no, $m) {
    echo "$m\n";
});
$d->exec("create table t(b blob); insert into t values('abc')");
t('blob', fn() => stream_get_contents($d->openBlob('t', 'b', 1)));
t('blob', fn() => stream_get_contents($d->openBlob('t', 'b', 1, 'main')));
t('blob', fn() => $d->openBlob('t', 'b', 1, null));
