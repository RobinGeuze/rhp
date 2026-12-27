<?php
// Callbacks kept by an extension take no object handle.
class A { function f($x) { return $x; } }
foreach (['PDO', 'Pdo\Sqlite', 'SQLite3'] as $c) {
    $a = new A;
    $p = $c === 'SQLite3' ? new SQLite3(':memory:') : new $c('sqlite::memory:');
    $n = spl_object_id(new stdClass);
    for ($i = 0; $i < 5; $i++) {
        $c === 'PDO' ? @$p->sqliteCreateFunction("f$i", [$a, 'f'], 1) : $p->createFunction("f$i", [$a, 'f'], 1);
    }
    echo $c, ' ', spl_object_id(new stdClass) - $n, "\n";
}
$n = spl_object_id(new stdClass);
ob_start([$a, 'f']);
$m = spl_object_id(new stdClass);
ob_end_clean();
echo 'ob_start ', $m - $n, "\n";
$h = curl_init();
$n = spl_object_id(new stdClass);
curl_setopt($h, CURLOPT_WRITEFUNCTION, [$a, 'f']);
echo 'curl ', spl_object_id(new stdClass) - $n, "\n";
