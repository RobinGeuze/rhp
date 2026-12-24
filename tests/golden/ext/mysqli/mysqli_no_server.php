<?php
// What ext/mysqli does without a server: its functions' checks, its classes
// and constants, and failures to connect.
mysqli_report(MYSQLI_REPORT_OFF);
set_error_handler(function ($no, $str) { echo "[$no] $str\n"; return true; });
function t(string $label, callable $f): void {
    try {
        $r = $f();
        echo $label, ': ';
        var_dump($r);
    } catch (Throwable $e) {
        echo $label, ': ', get_class($e), ': ', $e->getMessage(), "\n";
    }
}

$c = get_defined_constants(true)['mysqli'];
ksort($c);
unset($c['MYSQLI_IS_MARIADB']);
echo json_encode($c, JSON_PRETTY_PRINT), "\n";

foreach (['mysqli_driver', 'mysqli', 'mysqli_warning', 'mysqli_result', 'mysqli_stmt', 'mysqli_sql_exception'] as $class) {
    $rc = new ReflectionClass($class);
    echo $class, $rc->isFinal() ? ' final' : '', ' parent=', var_export(get_parent_class($class), true),
        ' implements=', implode(',', $rc->getInterfaceNames()), "\n";
    foreach ($rc->getProperties() as $p) {
        echo '  ', implode(' ', Reflection::getModifierNames($p->getModifiers())), ' ', $p->getType(), ' $', $p->getName(), "\n";
    }
    foreach ($rc->getMethods() as $m) {
        echo '  ', $m->getName(), '(', implode(', ', array_map(fn ($a) => $a->getType() . ' $' . $a->getName(), $m->getParameters())), ")\n";
    }
}
foreach (get_extension_funcs('mysqli') as $f) {
    echo $f, ' ', (new ReflectionFunction($f))->getNumberOfRequiredParameters(), "\n";
}

$m = mysqli_init();
t('query', fn () => $m->query('SELECT 1'));
t('query()', fn () => mysqli_query($m, 'SELECT 1'));
t('prepare', fn () => $m->prepare('SELECT 1'));
t('stmt_init()', fn () => mysqli_stmt_init($m));
$stmt = (new ReflectionClass('mysqli_stmt'))->newInstanceWithoutConstructor();
t('execute', fn () => $stmt->execute());
t('close statement', fn () => mysqli_stmt_close($stmt));
t('close', fn () => $m->close());
t('closed', fn () => $m->close());
t('host_info', fn () => $m->host_info);
t('connect_errno', fn () => $m->connect_errno);
t('unknown property', fn () => $m->nothing);
t('wrong object', fn () => mysqli_close(new stdClass));
t('no object', fn () => mysqli_query(null, 'x'));
t('result', fn () => new mysqli_result(mysqli_init()));
t('warning', fn () => (new ReflectionClass('mysqli_warning'))->newInstanceWithoutConstructor()->next());
t('serialize', fn () => serialize(mysqli_init()));
t('clone', fn () => clone mysqli_init());
t('report mode', fn () => mysqli_report(-1));
t('driver', fn () => (new mysqli_driver)->report_mode);
mysqli_report(MYSQLI_REPORT_OFF);
t('poll', fn () => mysqli_poll($a, $b, $c, 0));
t('escape', fn () => mysqli_init()->real_escape_string("a'b"));
t('options', fn () => mysqli_init()->options(12345, 1));
t('timeout', fn () => mysqli_init()->options(MYSQLI_OPT_CONNECT_TIMEOUT, 3));

$socket = __DIR__ . '/no-such.sock';
t('no socket', fn () => mysqli_connect('localhost', 'u', 'p', '', 0, $socket));
echo mysqli_connect_errno(), ' ', mysqli_connect_error(), "\n";
mysqli_report(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT);
t('no socket, strict', fn () => new mysqli('localhost', 'u', 'p', '', 0, $socket));
t('sqlstate', function () use ($socket) {
    try {
        new mysqli('localhost', 'u', 'p', '', 0, $socket);
    } catch (mysqli_sql_exception $e) {
        return [$e->getCode(), $e->getSqlState()];
    }
});
var_dump(mysqli_get_client_info() === 'mysqlnd ' . PHP_VERSION, mysqli_get_client_version() === PHP_VERSION_ID);
print_r(array_slice(mysqli_get_client_stats(), 0, 4));
var_dump(count(mysqli_get_client_stats()), extension_loaded('mysqlnd'), get_extension_funcs('mysqlnd'));
