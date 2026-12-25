<?php
// PDORow::$queryString, also where a column has that name.
$pdo = new PDO('sqlite::memory:');
$row = $pdo->query('select 1 as a, 2 as queryString, 3 as b')->fetch(PDO::FETCH_LAZY);
var_dump($row->queryString, $row['queryString'], isset($row->queryString), isset($row['queryString']), $row->a, $row[1]);
var_dump($row);
foreach ([function () use ($row) { $row->queryString = 1; }, function () use ($row) { unset($row->queryString); }] as $f) {
    try {
        $f();
    } catch (Error $e) {
        echo $e->getMessage(), "\n";
    }
}

// It is a declared property.
$p = new ReflectionProperty('PDORow', 'queryString');
echo $p, get_debug_type($p->getValue($row)), "\n";
var_dump(property_exists('PDORow', 'queryString'), isset($row->queryString), get_object_vars($row));
