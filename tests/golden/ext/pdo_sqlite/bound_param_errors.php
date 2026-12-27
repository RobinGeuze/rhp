<?php
// A parameter that cannot be bound leaves nothing behind, a closed stream is
// a TypeError in every error mode, and silent is silent.
set_error_handler(function ($no, $str) {
    echo "[$no] $str\n";
    return true;
});
function attempt(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        do {
            echo $e::class, ': ', $e->getMessage(), "\n";
        } while ($e = $e->getPrevious());
    }
}
foreach ([PDO::ERRMODE_SILENT, PDO::ERRMODE_WARNING, PDO::ERRMODE_EXCEPTION] as $mode) {
    echo "mode $mode\n";
    $db = new PDO('sqlite::memory:', null, null, [PDO::ATTR_ERRMODE => $mode]);
    $st = $db->prepare('select ? a');
    $closed = fopen(__FILE__, 'r');
    fclose($closed);
    $st->bindParam(1, $closed, PDO::PARAM_LOB);
    attempt(fn() => $st->execute());
    echo json_encode($st->errorInfo()), "\n";
    attempt(fn() => $st->bindValue(':x', 1));
    attempt(fn() => $st->bindValue(1, 1));
    attempt(fn() => $st->execute());
    attempt(fn() => $st->fetchObject('nope'));
    attempt(fn() => $st->fetchObject());
}
