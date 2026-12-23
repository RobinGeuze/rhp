<?php
// A constructor option that cannot be set does not stop the others: a later
// exception has it as its previous, except that argument errors are not
// raised while one is pending.
foreach ([
    [PDO::ATTR_ERRMODE => 'x', PDO::ATTR_CASE => 'y'],
    [PDO::ATTR_ERRMODE => 'x', PDO::ATTR_CASE => 99],
    [PDO::ATTR_CASE => 99, PDO::ATTR_ERRMODE => 77],
    [PDO::ATTR_ERRMODE => 4, PDO::ATTR_ORACLE_NULLS => 9, PDO::ATTR_CASE => []],
    [PDO::ATTR_STATEMENT_CLASS => ['nope'], PDO::ATTR_STRINGIFY_FETCHES => 'q'],
] as $options) {
    foreach ([fn() => new PDO('sqlite::memory:', null, null, $options), fn() => PDO::connect('sqlite::memory:', null, null, $options)] as $f) {
        try {
            $f();
            echo "connected\n";
        } catch (Throwable $e) {
            for (; $e; $e = $e->getPrevious()) {
                echo get_class($e), ': ', $e->getMessage(), "\n";
            }
        }
        echo "--\n";
    }
}
