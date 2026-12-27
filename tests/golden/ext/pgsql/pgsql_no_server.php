<?php
// What pgsql does without a connection. Every connection string is one libpq
// refuses, and names a port nobody listens on besides.
error_reporting(E_ALL);
set_error_handler(function (int $no, string $message): bool {
    echo "[$no] ", strtok($message, "\n"), "\n";
    return true;
});
function tr(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}

echo "-- no link\n";
foreach (['pg_close', 'pg_dbname', 'pg_host', 'pg_port', 'pg_options', 'pg_tty', 'pg_version', 'pg_ping', 'pg_last_error', 'pg_client_encoding',
    'pg_end_copy', 'pg_untrace', 'pg_last_oid', 'pg_get_pid', 'pg_num_rows'] as $f) {
    echo "$f: ";
    tr($f);
}
tr(fn() => pg_query('SELECT 1'));
tr(fn() => pg_query(null, 'SELECT 1'));
tr(fn() => pg_query_params('SELECT 1', []));
tr(fn() => pg_prepare('a', 'SELECT 1'));
tr(fn() => pg_execute('a', []));
tr(fn() => pg_put_line('x'));
tr(fn() => pg_lo_create());
tr(fn() => pg_lo_unlink(1));
tr(fn() => pg_set_client_encoding('UTF8'));
tr(fn() => pg_set_error_verbosity(PGSQL_ERRORS_VERBOSE));
tr(fn() => pg_parameter_status('server_version'));

echo "-- escaping\n";
$odd = "it's \\ \"q\" \0 \xFF \u{e9}\n";
tr(fn() => bin2hex(pg_escape_string("it's \\ \"q\" \u{e9}\n")));
tr(fn() => pg_escape_bytea($odd));
tr(fn() => pg_escape_literal('x'));
tr(fn() => pg_escape_identifier('x'));
foreach (['', '\\x', '\\x00fF', '\\x0', '\\xzz41', '\\x 41', 'a\\000b\\134\\\\', '\\9', "\\47'", '\\x41\\x42', '\\400', '\\12'] as $s) {
    tr(fn() => bin2hex(pg_unescape_bytea($s)));
}

echo "-- arguments\n";
tr(fn() => pg_connect('host=127.0.0.1 port=1 nonsense'));
tr(fn() => pg_connect());
tr(fn() => pg_connect([]));
tr(fn() => pg_pconnect("host=127.0.0.1 port=1 nosuch='x"));
tr(fn() => pg_fetch_row(null));
tr(fn() => pg_connection_status(1));

foreach (['pg_lo_import', 'pg_loimport', 'pg_lo_export', 'pg_loexport', 'pg_lo_open', 'pg_loopen', 'pg_lo_unlink', 'pg_lounlink',
    'pg_parameter_status', 'pg_escape_string', 'pg_escape_bytea', 'pg_escape_literal', 'pg_escape_identifier'] as $f) {
    foreach ([[], [1], ['a', 'b'], ['a', 'b', 'c'], [1, 2, 3, 4]] as $args) {
        echo $f, ' ', count($args), ': ';
        tr(fn() => $f(...$args));
    }
}

echo "-- classes\n";
foreach (['PgSql\Connection', 'PgSql\Result', 'PgSql\Lob'] as $c) {
    $r = new ReflectionClass($c);
    var_dump($r->isFinal(), $r->isInstantiable(), $r->isCloneable());
    tr(fn() => new $c);
    tr(fn() => $r->newInstanceWithoutConstructor());
    tr(fn() => unserialize('O:' . strlen($c) . ":\"$c\":0:{}"));
}
$constants = get_defined_constants(true)['pgsql'];
unset($constants['PGSQL_LIBPQ_VERSION'], $constants['PGSQL_LIBPQ_VERSION_STR']);
ksort($constants);
echo json_encode($constants, JSON_PRETTY_PRINT), "\n";
$ini = ini_get_all('pgsql');
ksort($ini);
echo json_encode($ini, JSON_PRETTY_PRINT), "\n";
var_dump(ini_set('pgsql.ignore_notice', '1'), ini_set('pgsql.max_links', '1'), extension_loaded('PgSQL'));
