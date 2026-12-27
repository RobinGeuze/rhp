<?php
// mysqli and pdo_mysql against a server that a forked child plays: no MySQL
// needed. It answers from a table and keeps what the client sent, which is
// printed at the end: the requests are compared with php's, not only the results.
error_reporting(E_ALL);
set_error_handler(function (int $no, string $message): bool {
    echo "[$no] $message\n";
    return true;
});

function field(string $name, int $type, int $charset = 63, int $flags = 0, int $decimals = 0): string
{
    $s = fn(string $s) => chr(strlen($s)) . $s;
    return $s('def') . $s('db') . $s('t') . $s('t') . $s($name) . $s($name)
        . pack('CvVCvCv', 12, $charset, 44, $type, $flags, $decimals, 0);
}

const EOF = "\xFE\0\0\x02\0";
const MORE = "\xFE\0\0\x0A\0"; // another result follows
const OK = "\0\0\0\x02\0\0\0";
const IN_TRANSACTION = "\0\0\0\x03\0\0\0";

function text_row(?string ...$values): string
{
    return implode('', array_map(fn($v) => $v === null ? "\xFB" : chr(strlen($v)) . $v, $values));
}

function error(int $no, string $state, string $message): string
{
    return "\xFF" . pack('v', $no) . "#$state$message";
}

/** The packets that answer one command. */
function answer(int $command, string $argument): array
{
    static $id = 0;
    $columns = [field('id', 3, flags: 0x4003), field('name', 253, 45), field('price', 246, decimals: 2)];
    $binary = [
        "\0\0" . pack('V', 1) . "\x05first" . "\x041.50",
        "\0\x08" . pack('V', 0xFFFFFFFE) . "\x040.10",
    ];
    if ($command === 0x03) {
        return match (true) {
            str_starts_with($argument, 'SELECT * FROM t') => ["\x03", ...$columns, EOF,
                text_row('1', 'first', '1.50'), text_row('-2', null, '0.10'), EOF],
            $argument === 'SELECT 1; SELECT 2' => [
                "\x01", field('1', 8), EOF, text_row('1'), MORE,
                "\x01", field('2', 8), EOF, text_row('2'), EOF],
            str_starts_with($argument, 'INSERT') => ["\0\x02\x2A\x03\0\x01\0"], // 2 rows, id 42, 1 warning
            $argument === 'SHOW WARNINGS' => [
                "\x03", field('Level', 253, 45), field('Code', 3), field('Message', 253, 45), EOF,
                text_row('Warning', '1265', "Data truncated for column 'id'"), EOF],
            str_starts_with($argument, 'BROKEN') => [error(1064, '42000', 'You have an error in your SQL syntax')],
            $argument === 'START TRANSACTION' => [IN_TRANSACTION],
            default => [OK],
        };
    }
    if ($command === 0x16 && str_starts_with($argument, 'BROKEN')) {
        return [error(1064, '42000', 'You have an error in your SQL syntax')];
    }
    return match ($command) {
        0x16 => ["\0" . pack('VvvCv', ++$id, 3, 1, 0, 0), field('?', 253), EOF, ...$columns, EOF],
        0x17 => ["\x03", ...$columns, EOF, ...$binary, EOF],
        0x1B => [EOF],
        0x01, 0x19 => [], // quit and close have no answer
        default => [OK],
    };
}

function read_packet($s): ?string
{
    $header = stream_get_contents($s, 4);
    if (strlen($header) < 4) {
        return null;
    }
    $length = unpack('V', substr($header, 0, 3) . "\0")[1];
    return $length ? stream_get_contents($s, $length) : '';
}

function send($s, int $sequence, string ...$packets): void
{
    $out = '';
    foreach ($packets as $p) {
        $out .= substr(pack('V', strlen($p)), 0, 3) . chr($sequence++) . $p;
    }
    fwrite($s, $out);
}

/** Serves one connection; returns what the client sent. */
function serve($s): string
{
    // No TLS and no compression, utf8mb4, mysql_native_password.
    send($s, 0, "\x0A8.4.13\0\x07\0\0\0abcdefgh\0\xDF\xF7\x2D\x02\0\x08\0\x15"
        . str_repeat("\0", 10) . "ijklmnopqrst\0mysql_native_password\0");
    $log = 'login ' . bin2hex($login = read_packet($s)) . "\n";
    if (str_contains($login, 'nobody')) {
        send($s, 2, error(1045, '28000', "Access denied for user 'nobody'@'localhost' (using password: YES)"));
        return $log;
    }
    send($s, 2, OK);
    while (($request = read_packet($s)) !== null) {
        $command = ord($request[0]);
        $argument = substr($request, 1);
        $log .= sprintf("%02x %s\n", $command, preg_match('/^[ -~]+$/D', $argument) ? $argument : bin2hex($argument));
        if ($packets = answer($command, $argument)) {
            send($s, 1, ...$packets);
        }
    }
    return $log;
}

$server = stream_socket_server('tcp://127.0.0.1:0');
$port = (int) substr(strrchr(stream_socket_get_name($server, false), ':'), 1);
[$ours, $theirs] = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0);
const CONNECTIONS = 5;
$pid = pcntl_fork();
if ($pid === 0) {
    fclose($ours);
    $log = '';
    for ($i = 1; $i <= CONNECTIONS; $i++) {
        $s = stream_socket_accept($server, 20);
        $log .= "connection $i\n" . serve($s);
        fclose($s);
    }
    fwrite($theirs, $log);
    fclose($theirs);
    posix_kill(posix_getpid(), SIGKILL); // no shutdown of the copied request
}
fclose($theirs);
fclose($server);

echo "== mysqli\n";
$m = new mysqli('127.0.0.1', 'user', 'secret', 'db', $port);
echo json_encode([$m->server_info, $m->server_version, $m->thread_id, $m->protocol_version, $m->character_set_name()]), "\n";
$m->set_charset('utf8mb4');
var_dump($m->real_escape_string("a'b\"c\\\0\n\x1A\u{20AC}"));
$r = $m->query('SELECT * FROM t');
var_dump($r->num_rows, $r->fetch_field_direct(2));
foreach ($r as $row) {
    var_dump($row);
}
$m->options(MYSQLI_OPT_INT_AND_FLOAT_NATIVE, true);
var_dump($m->query('SELECT * FROM t', MYSQLI_USE_RESULT)->fetch_all(MYSQLI_NUM));
$m->multi_query('SELECT 1; SELECT 2');
do {
    echo json_encode($m->store_result()->fetch_all()), "\n";
} while ($m->more_results() && $m->next_result());
var_dump($m->query("INSERT INTO t VALUES ('x')"), $m->affected_rows, $m->insert_id, $m->warning_count);
$w = $m->get_warnings();
echo json_encode([$w->errno, $w->sqlstate, $w->message]), "\n";
try {
    $m->query('BROKEN');
} catch (mysqli_sql_exception $e) {
    echo json_encode([$e->getCode(), $e->getSqlState(), $e->getMessage(), $m->error_list]), "\n";
}

echo "== mysqli_stmt\n";
$s = $m->prepare('SELECT * FROM t WHERE id > ?');
$s->bind_param('i', $id);
$id = '-300';
$s->execute();
$s->bind_result($a, $b, $c);
while ($s->fetch()) {
    var_dump($a, $b, $c);
}
$s->free_result();
$s->execute([1.5]);
var_dump($s->get_result()->fetch_object());
$s->close();
$m->begin_transaction(MYSQLI_TRANS_START_READ_ONLY, 'n');
$m->rollback();
var_dump($m->ping(), $m->select_db('other'), $m->autocommit(false));
$m->close();

echo "== denied\n";
try {
    new mysqli('127.0.0.1', 'nobody', 'secret', 'db', $port);
} catch (mysqli_sql_exception $e) {
    echo $e->getCode(), ' ', $e->getMessage(), "\n";
}
try {
    new PDO("mysql:host=127.0.0.1;port=$port;dbname=db", 'nobody', 'secret');
} catch (PDOException $e) {
    echo $e->getCode(), ' ', $e->getMessage(), "\n";
}

foreach ([true, false] as $emulate) {
    echo '== PDO, ', $emulate ? 'emulated' : 'native', " prepares\n";
    $db = new PDO("mysql:host=127.0.0.1;port=$port;dbname=db;charset=utf8mb4", 'user', 'secret', [
        PDO::ATTR_EMULATE_PREPARES => $emulate,
        Pdo\Mysql::ATTR_INIT_COMMAND => 'SET NAMES utf8mb4',
    ]);
    $s = $db->prepare('SELECT * FROM t WHERE name = :name');
    $s->execute(['name' => "O'Neil"]);
    var_dump($s->fetchAll(PDO::FETCH_ASSOC), $s->getColumnMeta(0));
    $db->beginTransaction();
    var_dump($db->exec('INSERT INTO t VALUES (1)'), $db->lastInsertId(), $db->commit());
    try {
        $db->query('BROKEN');
    } catch (PDOException $e) {
        echo $e->getMessage(), "\n";
    }
    $s = $db = null;
}

echo "== what the server got\n", stream_get_contents($ours);
pcntl_waitpid($pid, $status);
