<?php
// pgsql and pdo_pgsql against a server that a forked child plays: no
// PostgreSQL needed. It answers from a table, with replies a real server
// would not give among them, and keeps the queries, which are printed at the
// end: what the extensions send is compared with php's too.
error_reporting(E_ALL & ~E_DEPRECATED);
set_error_handler(function (int $no, string $message): bool {
    echo "[$no] ", trim($message), "\n";
    return true;
});

function message(string $type, string $body = ''): string
{
    return $type . pack('N', strlen($body) + 4) . $body;
}

/** RowDescription of name => type oid. */
function columns(array $columns, int $table = 0, int $format = 0): string
{
    $body = pack('n', count($columns));
    foreach ($columns as $name => $type) {
        $body .= "$name\0" . pack('NnNnNn', $table, 1, $type, -1, -1, $format);
    }
    return message('T', $body);
}

function row(?string ...$values): string
{
    $body = pack('n', count($values));
    foreach ($values as $v) {
        $body .= $v === null ? "\xFF\xFF\xFF\xFF" : pack('N', strlen($v)) . $v;
    }
    return message('D', $body);
}

function done(string $tag): string
{
    return message('C', "$tag\0");
}

function report(string $type, string $severity, string $state, string $text, string $more = ''): string
{
    return message($type, "S$severity\0V$severity\0C$state\0M$text\0$more\0");
}

const TYPES = ['b' => 16, 'raw' => 17, 'i' => 23, 'big' => 20, 'f' => 701, 'o' => 26, 's' => 25, 'j' => 114, 'u' => 999999];

/** What answers a query, without the ReadyForQuery. "" closes the connection. */
function answer(string $sql): string
{
    $row = fn(string $v) => row(...array_fill(0, count(TYPES), $v));
    return match (true) {
        str_starts_with($sql, 'GARBAGE') => columns(TYPES) . $row('garbage') . $row('') . $row("\xFF\0\xFE") . $row('-') . done('SELECT 4'),
        str_starts_with($sql, 'NUMBERS') => columns(TYPES)
            . row('t', '\x00ff', '-7', '9223372036854775807', '1.5', '7', 'text', '{"a":1}', 'x')
            . row('f', 'a\\000\\134b', '99999999999', '9223372036854775808', '-1e999', '4294967295', '', 'null', '')
            . row('true', '\xZZ', ' 1', '1.5', 'NaN', '-1', "\xE9", '', null)
            . row('T', '\x123', '1x', '-', 'Infinity', '', 'é', '[', '1')
            . row(...array_fill(0, count(TYPES), null)) . done('SELECT 5'),
        str_starts_with($sql, 'NAMES') => columns(['' => 25, "\xE9\n" => 25, '0' => 25, '-5' => 25, str_repeat('n', 70) => 25])
            . row('a', 'b', 'c', 'd', 'e') . done('SELECT 1'),
        str_starts_with($sql, 'NOCOLUMNS') => columns([]) . row() . row() . done('SELECT 2'),
        str_starts_with($sql, 'BINARY') => columns(['i' => 23, 's' => 25], format: 1) . row("\0\0\1\2", 'x') . done('SELECT 1'),
        str_starts_with($sql, 'TAG') => done(match ($sql) {
            'TAG 1' => '',
            'TAG 2' => 'INSERT 0 99999999999999999999999',
            'TAG 3' => 'INSERT 12345 3',
            'TAG 4' => 'UPDATE x',
            'TAG 5' => 'DELETE -4',
            default => 'WHAT 5 6 7',
        }),
        $sql === '' => message('I'),
        str_starts_with($sql, 'NOTICE') => report('N', 'NOTICE', '00000', 'first') . report('N', 'WARNING', '01000', "second\nline")
            . done('DO') . report('N', 'NOTICE', '00000', 'third'),
        str_starts_with($sql, 'NAMELESS') => message('E', "\0"),
        str_starts_with($sql, 'ERROR') => report('E', 'ERROR', '42P01', 'relation "x" does not exist', "P15\0sschema\0ttable\0Fparse.c\0L1\0Rparser\0Dthe detail\0Hthe hint\0"),
        str_starts_with($sql, 'STATE') => report('E', 'ERROR', "4\xE9%s", 'odd state'),
        str_starts_with($sql, 'ROWTHENERROR') => columns(['i' => 23]) . row('1') . report('E', 'ERROR', '22012', 'division by zero'),
        str_starts_with($sql, 'WRONGCOUNT') => columns(['i' => 23, 's' => 25]) . row('1') . done('SELECT 1'),
        str_starts_with($sql, 'MULTI') => columns(['i' => 23]) . row('1') . done('SELECT 1') . done('UPDATE 3') . columns(['i' => 23]) . row('2') . done('SELECT 1'),
        str_starts_with($sql, 'COPY OUT'), stripos($sql, 'to stdout') !== false => message('H', "\0" . pack('nn', 1, 0))
            . message('d', "1\tone\n") . message('d', '') . message('d', "\\N\t\xE9\n") . message('d', 'no newline') . message('c') . done('COPY 4'),
        str_starts_with($sql, 'COPY IN'), stripos($sql, 'from stdin') !== false => message('G', "\0" . pack('nn', 1, 0)),
        str_starts_with($sql, 'BOTH') => message('W', "\0" . pack('nn', 1, 0)),
        str_starts_with($sql, 'NOTIFY') => message('A', pack('N', 77) . "channel\0payload\0") . message('A', pack('N', 78) . "\0\0") . done('NOTIFY'),
        str_starts_with($sql, 'PARAMETER') => message('S', "client_encoding\0NOSUCH\0") . message('S', "\0\0") . done('SET'),
        str_starts_with($sql, 'UNKNOWN') => message('?', 'what is this'),
        str_starts_with($sql, 'LENGTH') => 'T' . pack('N', 2),
        str_starts_with($sql, 'CUT') => substr(columns(['i' => 23]) . row('1'), 0, -3),
        str_contains($sql, 'pg_proc') => columns(['proname' => 19, 'oid' => 26]) . implode('', array_map(
            fn($n, $i) => row($n, (string) $i),
            ['lo_open', 'lo_close', 'lo_creat', 'lo_create', 'lo_unlink', 'lo_lseek', 'lo_lseek64', 'lo_tell', 'lo_tell64', 'lo_truncate', 'lo_truncate64', 'loread', 'lowrite'],
            range(1, 13))) . done('SELECT 13'),
        str_contains($sql, 'pg_attribute') => columns(['attname' => 19, 'attnum' => 21, 'typname' => 19, 'attlen' => 21, 'attnotnull' => 16, 'atthasdef' => 16, 'attndims' => 23, 'typtype' => 18, 'description' => 25])
            . row('id', '1', 'int4', '4', 't', 't', '0', 'b', null)
            . row('name', 'x', 'nosuchtype', '-1', '', 'maybe', '99999999999', 'e', '')
            . row('', '-3', '', '', null, null, null, null, 'd') . done('SELECT 3'),
        str_contains($sql, 'pg_type') => columns(['oid' => 26, 'typname' => 19]) . row('25', 'text') . row('x', '') . row(null, null) . done('SELECT 3'),
        str_contains($sql, 'pg_class') => columns(['relname' => 19]) . done('SELECT 0'),
        str_starts_with($sql, 'NUMBERED') => columns(['a' => 25, '7' => 25, 'z' => 25]) . row('x', 'y', '1') . done('SELECT 1'),
        str_starts_with($sql, 'NAN') => columns(['f' => 701, 'i' => 23]) . row('NaN', '2') . done('SELECT 1'),
        str_starts_with($sql, 'ROW') => columns(['id' => 23, 'name' => 25]) . row('1', 'one') . row('2', null) . done('SELECT 2'),
        default => done('DO'),
    };
}

/** What answers a function call (large objects). */
function called(int $function, int $n): string
{
    return message('V', match ($function) {
        1 => pack('N', 4) . pack('N', 3),
        12 => match ($n) {
            0 => pack('N', 5) . 'hello',
            1 => pack('N', 0),
            2 => "\xFF\xFF\xFF\xFF",
            default => pack('N', 10) . '0123456789',
        },
        7, 9 => pack('N', 8) . pack('J', -1),
        13 => pack('N', 4) . pack('N', 0x7FFFFFFF),
        3, 4 => pack('N', 4) . "\0\0\0\0",
        default => pack('N', 4) . "\0\0\0\0",
    });
}

function read($c, int $n): string
{
    $s = '';
    while (strlen($s) < $n && ($r = fread($c, $n - strlen($s))) !== '' && $r !== false) {
        $s .= $r;
    }
    return $s;
}

function serve($c, $log): void
{
    if (($n = read($c, 4)) === '') {
        return;
    }
    read($c, unpack('N', $n)[1] - 4);
    $ready = message('Z', 'I');
    fwrite($c, message('R', pack('N', 0)) . message('S', "server_version\0" . "18.1\0") . message('S', "client_encoding\0UTF8\0")
        . message('S', "standard_conforming_strings\0on\0") . message('K', pack('NN', 4242, 1)) . $ready);
    $sql = '';
    $calls = 0;
    while (($type = read($c, 1)) !== '') {
        $body = read($c, unpack('N', read($c, 4))[1] - 4);
        if ($type === 'X') {
            return;
        }
        if ($type !== 'S' && $type !== 'H') {
            fwrite($log, $type . ' ' . addcslashes($type === 'F' ? substr($body, 0, 4) : $body, "\0..\37\\\177..\377") . "\n");
        }
        switch ($type) {
            case 'Q':
                $sql = rtrim($body, "\0");
                $reply = answer($sql);
                fwrite($c, $reply);
                if (str_starts_with($sql, 'CUT') || str_starts_with($sql, 'BYE')) {
                    return;
                }
                if (!str_starts_with($sql, 'COPY IN') && stripos($sql, 'from stdin') === false && !str_starts_with($sql, 'BOTH')) {
                    fwrite($c, $ready);
                }
                break;
            case 'c': fwrite($c, done('COPY 2') . $ready); break;
            case 'f': fwrite($c, report('E', 'ERROR', '57014', 'COPY failed') . $ready); break;
            case 'F': fwrite($c, called(unpack('N', $body)[1], $calls) . $ready); $calls += unpack('N', $body)[1] === 12 ? 1 : 0; break;
            case 'P': $sql = explode("\0", $body)[1]; fwrite($c, str_starts_with($sql, 'ERROR') ? answer($sql) : message('1')); break;
            case 'B': fwrite($c, message('2')); break;
            case 'D': break;
            case 'E':
                $reply = answer($sql);
                fwrite($c, $reply[0] === 'T' ? $reply : message('n') . $reply);
                break;
            case 'C': fwrite($c, message('3')); break;
            case 'S': fwrite($c, $ready); break;
        }
    }
}

$server = stream_socket_server('tcp://127.0.0.1:0');
$log = tmpfile();
$port = (int) substr(strrchr(stream_socket_get_name($server, false), ':'), 1);
$child = pcntl_fork();
if ($child === 0) {
    restore_error_handler();
    error_reporting(0);
    pcntl_signal(SIGCHLD, SIG_IGN);
    while ($c = @stream_socket_accept($server, 30)) {
        if (pcntl_fork() === 0) {
            serve($c, $log);
            break;
        }
        fclose($c);
    }
    posix_kill(posix_getpid(), SIGKILL);
}
$conn = "host=127.0.0.1 port=$port dbname=d user=u password=p sslmode=disable gssencmode=disable";

function show(string $title, callable $f): void
{
    echo "-- $title\n";
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', trim(preg_replace('/port \d+/', 'port N', $e->getMessage())), "\n";
    }
}

$connect = fn() => pg_connect($GLOBALS['conn'], PGSQL_CONNECT_FORCE_NEW);
$db = $connect();
foreach (['GARBAGE', 'NUMBERS', 'NAMES', 'NOCOLUMNS', 'BINARY', 'WRONGCOUNT', 'MULTI', 'ROWTHENERROR'] as $q) {
    show($q, function () use ($db, $q) {
        if (!$r = pg_query($db, $q)) {
            return pg_last_error($db);
        }
        for ($i = 0; $i < pg_num_fields($r); $i++) {
            echo json_encode([pg_field_name($r, $i), pg_field_type_oid($r, $i), pg_field_size($r, $i), pg_field_prtlen($r, 0, $i), pg_field_is_null($r, 0, $i)], JSON_INVALID_UTF8_SUBSTITUTE), "\n";
        }
        return [pg_num_rows($r), pg_affected_rows($r), pg_fetch_all($r), pg_last_oid($r)];
    });
}
for ($i = 1; $i < 7; $i++) {
    show("TAG $i", fn() => ($r = pg_query($db, "TAG $i")) ? [pg_affected_rows($r), pg_last_oid($r), pg_result_status($r, PGSQL_STATUS_STRING)] : pg_last_error($db));
}
show('empty query', fn() => pg_query($db, ''));
show('notices', fn() => [pg_query($db, 'NOTICE'), pg_last_notice($db, PGSQL_NOTICE_ALL), pg_last_notice($db, PGSQL_NOTICE_CLEAR), pg_last_notice($db)]);
foreach (['ERROR', 'STATE', 'NAMELESS'] as $q) {
    show($q, function () use ($db, $q) {
        pg_send_query($db, $q);
        $r = pg_get_result($db);
        return array_map(fn($f) => pg_result_error_field($r, $f), [PGSQL_DIAG_SEVERITY, PGSQL_DIAG_SQLSTATE, PGSQL_DIAG_MESSAGE_PRIMARY,
            PGSQL_DIAG_MESSAGE_DETAIL, PGSQL_DIAG_MESSAGE_HINT, PGSQL_DIAG_STATEMENT_POSITION, PGSQL_DIAG_SCHEMA_NAME, PGSQL_DIAG_CONTEXT, PGSQL_DIAG_SOURCE_LINE]);
    });
}
show('notifications', fn() => [pg_query($db, 'NOTIFY'), pg_get_notify($db, PGSQL_ASSOC), pg_get_notify($db, PGSQL_NUM), pg_get_notify($db)]);
show('parameters', fn() => [pg_query($db, 'PARAMETER'), pg_client_encoding($db), pg_parameter_status($db, 'server_version'), pg_parameter_status($db, 'none')]);
show('copy to', fn() => pg_copy_to($db, 't'));
show('copy from', fn() => pg_copy_from($db, 't', ["1\tx\n", "2\ty", '', 5]));
show('copy from with an exception', fn() => pg_copy_from($db, 't', (function () { yield 'a'; throw new Exception('stop'); })()));
show('copy in by hand', fn() => [pg_query($db, 'COPY IN'), pg_put_line($db, "a\n"), pg_put_line($db, "b\n"), pg_end_copy($db), pg_query($db, 'SELECT 1')]);
show('large object', function () use ($db) {
    $lo = pg_lo_open($db, 5, 'r+');
    foreach ([10, 10, 10, 10, 10] as $n) {
        $s = pg_lo_read($lo, $n);
        var_dump(is_string($s) ? strlen($s) : $s);
    }
    return [pg_lo_write($lo, 'abc'), pg_lo_seek($lo, 0), pg_lo_tell($lo), pg_lo_truncate($lo, 1), pg_lo_create($db), pg_lo_unlink($db, 5), pg_lo_close($lo)];
});
show('meta data', fn() => pg_meta_data($db, 'some.table', true));
show('convert', fn() => pg_convert($db, 't', ['id' => 'x1']));
show('convert unknown', fn() => pg_convert($db, 't', ['name' => 'x', 'none' => 1]));
show('insert', fn() => pg_insert($db, 't', ['id' => 5], PGSQL_DML_STRING));
show('field table', fn() => pg_field_table(pg_query($db, 'ROW'), 0));
show('parameters of a query', fn() => pg_fetch_all(pg_query_params($db, 'ROW', [null, true, 1.5, "a\0b", -1])));
show('prepared', fn() => [pg_prepare($db, 'st', 'ROW'), pg_fetch_object(pg_execute($db, 'st', [])), pg_close_stmt($db, 'st')]);
show('asynchronous', function () use ($db) {
    pg_send_query($db, 'MULTI');
    $all = [];
    while ($r = pg_get_result($db)) {
        $all[] = [pg_result_status($r), pg_fetch_all($r)];
    }
    return $all;
});
show('a result outlives its connection', function () use ($connect) {
    $db = $connect();
    $r = pg_query($db, 'ROW');
    pg_close($db);
    unset($db);
    return pg_fetch_all($r);
});
show('a handler closes the connection', function () use ($connect) {
    $db = $connect();
    set_error_handler(function (int $no, string $message) use ($db) {
        echo "[$no] ", trim($message), "\n";
        pg_close($db);
    });
    try {
        return [pg_query($db, 'ERROR'), pg_query($db, 'ROW')];
    } finally {
        restore_error_handler();
    }
});
foreach (['CUT', 'LENGTH', 'UNKNOWN'] as $q) {
    show($q, function () use ($connect, $q) {
        $db = $connect();
        $r = pg_query($db, $q);
        return [$r ? pg_result_status($r, PGSQL_STATUS_STRING) : $r, pg_connection_status($db) === PGSQL_CONNECTION_BAD];
    });
}

$pdo = new PDO("pgsql:$conn");
foreach (['GARBAGE', 'NUMBERS', 'NAMES', 'NOCOLUMNS', 'BINARY', 'WRONGCOUNT', 'MULTI', 'ERROR', 'STATE', 'NAMELESS', 'COPY OUT'] as $q) {
    show("PDO $q", function () use ($pdo, $q) {
        $all = $pdo->query($q)->fetchAll(PDO::FETCH_NUM);
        array_walk_recursive($all, fn(&$v) => $v = is_resource($v) ? 'stream: ' . bin2hex(stream_get_contents($v)) : $v);
        return $all;
    });
}
$pdo = new Pdo\Pgsql("pgsql:$conn", options: [PDO::ATTR_ERRMODE => PDO::ERRMODE_WARNING]);
$pdo->setNoticeCallback(fn($m) => print('notice: ' . trim($m) . "\n"));
show('PDO tags', fn() => array_map(fn($i) => $pdo->exec("TAG $i"), range(1, 6)));
show('PDO notices', fn() => $pdo->exec('NOTICE'));
show('PDO notify', fn() => [$pdo->exec('NOTIFY'), $pdo->getNotify(PDO::FETCH_ASSOC), $pdo->getNotify(), $pdo->getNotify()]);
show('PDO copy', fn() => [$pdo->copyToArray('t'), $pdo->copyFromArray('t', ["1\tx", '', "2\ty\n"])]);
show('PDO meta', fn() => $pdo->query('ROW')->getColumnMeta(0));
show('PDO prepared', function () use ($pdo) {
    $st = $pdo->prepare('ROW WHERE a = :a AND b = ? OR c = \':x\'');
    return $st;
});
show('PDO parameters', function () use ($pdo) {
    $st = $pdo->prepare('ROW WHERE a = :a AND b = :b AND c = :a');
    $st->bindValue(':a', true, PDO::PARAM_BOOL);
    $st->bindValue(':b', "x\0y", PDO::PARAM_LOB);
    return [$st->execute(), $st->fetchAll(PDO::FETCH_ASSOC), $st->rowCount()];
});
foreach (["ROW '{}' ?? 'a'", 'ROW a ??| :a', 'ROW $$ ? $$ ? $x$ ?? $x$', "ROW E'\\' ?' ? '\\'"] as $q) {
    foreach ([null, [1], ['a' => 1]] as $values) {
        show("PDO $q " . json_encode($values), fn() => $pdo->prepare($q)->execute($values));
    }
}
show('PDO last id', fn() => $pdo->lastInsertId('seq'));
// COPY FROM reads a Traversable row by row: each is sent before the next is asked for.
class Steps implements Iterator
{
    private int $i = 0;
    public function __construct(private string $throwsAt = '') {}
    private function step(string $name): void
    {
        echo $name, $this->i, ' ';
        $name . $this->i === $this->throwsAt && throw new Exception("at $this->throwsAt");
    }
    public function rewind(): void { $this->step('rewind'); }
    public function valid(): bool { $this->step('valid'); return $this->i < 2; }
    public function current(): mixed { $this->step('current'); return "$this->i\tx"; }
    public function key(): mixed { $this->step('key'); return $this->i; }
    public function next(): void { $this->step('next'); $this->i++; }
}
class Aggregate implements IteratorAggregate
{
    public function __construct(private ?Iterator $it) {}
    public function getIterator(): Iterator { return $this->it ?? throw new Exception('no iterator'); }
}
class Row { public function __construct(private bool $throws) {} public function __toString(): string { return $this->throws ? throw new Exception('no string') : "5\ts"; } }
$rows = [
    'an iterator' => fn() => new Steps,
    'an aggregate' => fn() => new Aggregate(new Steps),
    'rewind() throws' => fn() => new Steps('rewind0'),
    'valid() throws' => fn() => new Steps('valid1'),
    'current() throws' => fn() => new Steps('current1'),
    'next() throws' => fn() => new Steps('next1'),
    'getIterator() throws' => fn() => new Aggregate(null),
    'an ArrayObject' => fn() => new ArrayObject(["1\ta", 2]),
    'a finished generator' => function () { $g = (fn() => yield 1)(); foreach ($g as $_); return $g; },
    'odd rows' => fn() => (function () { try { yield new Row(false); yield null; yield 7; yield "a\n"; yield ''; } finally { echo 'finally '; } })(),
    'a row that throws' => fn() => (function () { try { yield 'a'; yield new Row(true); echo 'never '; } finally { echo 'finally '; } })(),
    'an array for a row' => fn() => (function () { yield ['a']; })(),
];
foreach ($rows as $name => $make) {
    show("copy from: $name", function () use ($connect, $make) {
        $db = $connect();
        try {
            return pg_copy_from($db, 't', $make());
        } catch (Exception $e) {
            echo str_replace(__DIR__ . '/', '', preg_replace('/\(\d+\): /', ': ', $e->getTraceAsString())), "\n";
            throw $e;
        } finally {
            echo 'status ', $status = pg_transaction_status($db), "\n";
            // (php never gets away from a connection that is left in a COPY)
            $status === PGSQL_TRANSACTION_ACTIVE && pg_end_copy($db);
        }
    });
    show("PDO copy from: $name", function () use ($conn, $make) {
        $db = new Pdo\Pgsql("pgsql:$conn");
        try {
            return $db->copyFromArray('t', $make());
        } finally {
            echo 'in transaction ', json_encode($db->inTransaction()), "\n";
        }
    });
}

$db = $connect();
class Typed { public int $a; private $z; }
class Magic { public function __set(string $name, mixed $value): void { echo "set $name\n"; } }
foreach (['Typed', 'Magic', 'Closure', 'Generator', 'Directory'] as $class) {
    show("an object of $class", fn() => (array) pg_fetch_object(pg_query($db, 'NUMBERED'), null, $class));
    show("an object of $class without properties", fn() => (array) pg_fetch_object(pg_query($db, 'NOCOLUMNS'), null, $class));
}
foreach ([null, 1.5, true, NAN, INF, 1e30, []] as $field) {
    foreach (['pg_fetch_result', 'pg_field_is_null', 'pg_field_prtlen'] as $f) {
        show("$f " . json_encode($field, JSON_PARTIAL_OUTPUT_ON_ERROR), fn() => $f(pg_query($db, 'ROW'), 0, $field));
    }
}
show('convert floats', fn() => [pg_convert($db, 't', ['id' => 1.5]), pg_convert($db, 't', ['id' => NAN]), pg_convert($db, 't', ['id' => 1e30])]);
show('verbosity', fn() => [pg_set_error_verbosity($db, -1), pg_set_error_verbosity($db, PGSQL_ERRORS_DEFAULT),
    pg_set_error_context_visibility($db, -1), pg_set_error_context_visibility($db, PGSQL_SHOW_CONTEXT_ERRORS)]);
show('trace to memory', fn() => [pg_trace('php://memory', 'w', $db), pg_query($db, 'TAG 1') !== false, pg_untrace($db)]);
show('the end of a socket', function () use ($db) {
    $s = pg_socket($db);
    return [feof($s), stream_get_contents($s), feof($s)];
});
show('PDO NAN as a string', function () use ($pdo) {
    $pdo->setAttribute(PDO::ATTR_STRINGIFY_FETCHES, true);
    return $pdo->query('NAN')->fetch(PDO::FETCH_NUM);
});
foreach ([PDO::ERRMODE_SILENT, PDO::ERRMODE_WARNING, PDO::ERRMODE_EXCEPTION] as $mode) {
    show("PDO escapeIdentifier $mode", function () use ($pdo, $mode) {
        $pdo->setAttribute(PDO::ATTR_ERRMODE, $mode);
        return [$pdo->escapeIdentifier('a"b'), $pdo->escapeIdentifier("\xE9")];
    });
}
unset($pdo, $db);

posix_kill($child, SIGKILL);
pcntl_waitpid($child, $status);
rewind($log);
echo "== sent\n", stream_get_contents($log);
