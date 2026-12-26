<?php
// ext/ftp against a server this test plays: what php-src's own server.inc
// does not do (active mode, IPv6, TLS data connections, broken answers,
// callbacks that throw, connections freed in the middle).
set_error_handler(function ($no, $msg) { echo "  [$no] ", preg_replace(['/(?<=invalid failed: ).*|(?<=SSL_read on shutdown: ).*|(?<=in progress \()\d+|(?<=\(127,0,0,1,)\d+,\d+/', '/^(\w+\(\): )(Connection|Operation) timed out/'], ['TEXT', '$1timed out'], $msg), "\n"; return true; });

$key = openssl_pkey_new(['private_key_type' => OPENSSL_KEYTYPE_EC, 'curve_name' => 'prime256v1']);
$csr = openssl_csr_new(['commonName' => 'localhost'], $key);
$crt = openssl_csr_sign($csr, null, $key, 2);
openssl_x509_export($crt, $pem);
openssl_pkey_export($key, $keypem);
$cert = tempnam(sys_get_temp_dir(), 'ftp');
file_put_contents($cert, $pem . $keypem);

/** A server that answers commands from $script: 'CMD' => reply|closure. */
function serve(string $addr, array $script, ?string $cert = null): int {
    global $pids;
    $ctx = stream_context_create(['ssl' => ['local_cert' => $cert, 'session_id_context' => 'ftp', 'session_cache' => true]]);
    $listen = stream_socket_server("tcp://$addr:0", context: $ctx);
    $name = stream_socket_get_name($listen, false);
    if ($pid = pcntl_fork()) { $pids[] = $pid; return (int) substr($name, strrpos($name, ':') + 1); }
    set_error_handler(fn() => true);
    $c = stream_socket_accept($listen);
    $data = null;
    $st = (object) ['passive' => null, 'active' => null, 'tls' => false, 'cert' => $cert, 'files' => ["a" => "line one\r\nline two\r\n", 'big' => str_repeat("0123456789abcdef", 4096)], 'rest' => 0];
    $open = function () use ($st, $ctx) {
        $d = $st->passive ? stream_socket_accept($st->passive) : stream_socket_client($st->active, context: $ctx);
        if ($st->tls) { stream_socket_enable_crypto($d, true, STREAM_CRYPTO_METHOD_TLS_SERVER); }
        return $d;
    };
    $close = function ($d) use ($st) { if (!$st->tls) { stream_socket_shutdown($d, STREAM_SHUT_WR); while (!feof($d) && fread($d, 100) !== ''); } fclose($d); };
    fwrite($c, $script['hello'] ?? "220-many\r\n220-lines\r\n220 ready\r\n");
    while (($line = fgets($c)) !== false) {
        [$cmd, $arg] = explode(' ', rtrim($line, "\r\n"), 2) + ['', ''];
        if (isset($script[$cmd])) {
            $r = $script[$cmd];
            if ($r instanceof Closure) { $r = $r($c, $arg, $st, $open); }
            if ($r === false) { break; }
            if ($r !== null) { fwrite($c, $r); continue; }
        }
        switch ($cmd) {
            case 'AUTH': fwrite($c, "234 go\r\n"); stream_socket_enable_crypto($c, true, STREAM_CRYPTO_METHOD_TLS_SERVER); break;
            case 'PBSZ': fwrite($c, "200 ok\r\n"); break;
            case 'PROT': $st->tls = true; fwrite($c, "200 ok\r\n"); break;
            case 'USER': fwrite($c, "331 pass?\r\n"); break;
            case 'PASS': fwrite($c, $arg === 'secret' ? "230 in\r\n" : "530 no\r\n"); break;
            case 'TYPE': fwrite($c, "200 type $arg\r\n"); break;
            case 'QUIT': fwrite($c, "221 bye\r\n"); break 2;
            case 'REST': $st->rest = (int) $arg; fwrite($c, "350 rest\r\n"); break;
            case 'SIZE': fwrite($c, isset($st->files[$arg]) ? '213 ' . strlen($st->files[$arg]) . "\r\n" : "550 none\r\n"); break;
            case 'PASV': case 'EPSV':
                $st->active = null;
                $st->passive = stream_socket_server("tcp://$addr:0", context: $ctx);
                $n = stream_socket_get_name($st->passive, false);
                $p = (int) substr($n, strrpos($n, ':') + 1);
                fwrite($c, $cmd === 'EPSV' ? "229 Extended (|||$p|)\r\n" : '227 Passive (127,0,0,1,' . ($p >> 8) . ',' . ($p & 255) . ")\r\n");
                break;
            case 'PORT': $n = explode(',', $arg); $st->passive = null; $st->active = "tcp://$n[0].$n[1].$n[2].$n[3]:" . ($n[4] * 256 + $n[5]); fwrite($c, "200 port\r\n"); break;
            case 'EPRT': [, , $ip, $p] = explode('|', $arg); $st->passive = null; $st->active = "tcp://[$ip]:$p"; fwrite($c, "200 eprt\r\n"); break;
            case 'RETR':
                if (!isset($st->files[$arg])) { fwrite($c, "550 none\r\n"); break; }
                fwrite($c, "150 here\r\n"); $d = $open(); fwrite($d, substr($st->files[$arg], $st->rest)); $st->rest = 0; $close($d); fwrite($c, "226 done\r\n"); break;
            case 'STOR': case 'APPE':
                fwrite($c, "150 send\r\n"); $d = $open(); $got = stream_get_contents($d); fclose($d);
                $st->files[$arg] = ($cmd === 'APPE' ? $st->files[$arg] ?? '' : substr($st->files[$arg] ?? '', 0, $st->rest)) . $got; $st->rest = 0;
                fwrite($c, "226 stored\r\n"); break;
            case 'NLST': fwrite($c, "150 list\r\n"); $d = $open(); fwrite($d, implode("\r\n", array_keys($st->files)) . "\r\n"); $close($d); fwrite($c, "226 done\r\n"); break;
            default: fwrite($c, "500 what is $cmd?\r\n");
        }
    }
    if (!isset($script['cut'])) { @fclose($c); }
    posix_kill(getmypid(), SIGKILL);
}
function attempt(callable $f): void {
    try { var_dump($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; }
}
function mem(string $s = '') { $f = fopen('php://memory', 'w+'); fwrite($f, $s); rewind($f); return $f; }
function all($f): string { rewind($f); return stream_get_contents($f); }

foreach (['active' => ['127.0.0.1', false, false], 'passive' => ['127.0.0.1', true, false], 'active v6' => ['[::1]', false, false], 'passive v6' => ['[::1]', true, false], 'tls active' => ['127.0.0.1', false, true], 'tls passive' => ['127.0.0.1', true, true]] as $name => [$addr, $pasv, $tls]) {
    echo "-- $name\n";
    $port = serve($addr, [], $cert);
    $f = ($tls ? 'ftp_ssl_connect' : 'ftp_connect')(trim($addr, '[]'), $port, 10);
    attempt(fn() => ftp_login($f, 'me', 'wrong'));
    attempt(fn() => ftp_login($f, 'me', 'secret'));
    attempt(fn() => ftp_pasv($f, $pasv));
    attempt(fn() => ftp_nlist($f, '.'));
    $m = mem();
    attempt(fn() => ftp_fget($f, $m, 'a', FTP_ASCII));
    var_dump(all($m));
    attempt(fn() => ftp_fget($f, $m = mem(), 'big') && md5(all($m)) === md5(str_repeat("0123456789abcdef", 4096)));
    attempt(fn() => ftp_fput($f, 'b', mem("x\ny\n"), FTP_ASCII));
    attempt(fn() => ftp_size($f, 'b'));
    attempt(fn() => ftp_fput($f, 'b', mem("x\r\ny\r\nmore"), FTP_BINARY, FTP_AUTORESUME));
    $m = mem("x\r");
    attempt(fn() => ftp_fget($f, $m, 'b', FTP_BINARY, FTP_AUTORESUME));
    var_dump(all($m));
    $m = mem();
    $r = ftp_nb_fget($f, $m, 'big');
    while ($r === FTP_MOREDATA) { $r = ftp_nb_continue($f); }
    var_dump($r === FTP_FINISHED, strlen(all($m)));
    $src = mem(str_repeat("line\n", 3000)); // (php keeps no reference to it)
    $r = ftp_nb_fput($f, "c", $src, FTP_ASCII);
    while ($r === FTP_MOREDATA) { $r = ftp_nb_continue($f); }
    var_dump($r === FTP_FINISHED, ftp_size($f, 'c'));
    attempt(fn() => ftp_nb_continue($f));
    attempt(fn() => ftp_fget($f, mem(), 'none'));
    attempt(fn() => ftp_close($f));
    attempt(fn() => ftp_close($f));
    attempt(fn() => ftp_pwd($f));
}

echo "-- answers that are not right\n";
$answers = [
    'MKD' => "257 \"unfinished\r\n", 'PWD' => "257 none\r\n", 'SYST' => "215    UNIX Type: L8\r\n", 'CWD' => "250-a\r\n 250 b\r\n250\r\n250 c\r\n",
    'ALLO' => "202 no need\r\n", 'MDTM' => "213 2024\r\n", 'SITE' => "200 ok\n", 'NOOP' => "200-1\r200-2\n\r\n200 3\r\n", 'STAT' => "2x0 a\r\n211 \r\n",
    'PASV' => "227 (1,2,3,4,5)\r\n", 'RNFR' => "350 go\r\n", 'DELE' => str_repeat('x', 5000) . "\r\n250 ok\r\n", 'CDUP' => "250 " . "nul\0nul\r\n",
];
$port = serve('127.0.0.1', $answers);
$f = ftp_connect('127.0.0.1', $port, 5);
attempt(fn() => ftp_mkdir($f, 'd'));
attempt(fn() => ftp_pwd($f));
attempt(fn() => ftp_systype($f));
attempt(fn() => ftp_systype($f));
attempt(fn() => ftp_chdir($f, 'd'));
attempt(function () use ($f) { $r = 5; return [ftp_alloc($f, 10, $r), $r, ftp_alloc($f, -1)]; });
attempt(fn() => ftp_mdtm($f, 'd'));
attempt(fn() => ftp_site($f, 'x'));
attempt(fn() => ftp_chmod($f, 0644, 'x'));
attempt(fn() => ftp_chmod($f, 0644, ''));
attempt(fn() => ftp_raw($f, 'NOOP'));
attempt(fn() => ftp_raw($f, "NOOP\r\nDELE x"));
attempt(fn() => ftp_raw($f, 'STAT'));
attempt(fn() => ftp_raw($f, str_repeat('y', 5000)));
attempt(fn() => ftp_chdir($f, "a\nb"));
attempt(fn() => ftp_rename($f, 'a', 'b'));
attempt(fn() => ftp_pasv($f, true));
attempt(fn() => ftp_nlist($f, "a\0b"));
attempt(fn() => ftp_cdup($f));
attempt(fn() => ftp_delete($f, 'x'));
attempt(fn() => ftp_delete($f, 'x'));
attempt(fn() => ftp_get($f, '', 'x'));
attempt(fn() => ftp_fget($f, mem(), 'x', 7));
attempt(fn() => clone $f);
attempt(fn() => serialize($f));
attempt(fn() => new FTP\Connection);
attempt(function () use ($f) { $f->x = 1; });

echo "-- listings\n";
$lists = ['MLSD' => function ($c, $arg, $st, $open) {
    fwrite($c, "150 list\r\n"); $d = $open();
    fwrite($d, "type=file;size=3; a b\r\nnospace\r\ntype=file name\r\nbroken; x\r\n12=x;=; \r\n; y\r\ntype=dir; cut"); fclose($d);
    return "226 done\r\n";
}, 'LIST' => fn($c, $arg) => $arg === '-R x' ? "226 empty\r\n" : "150 but no connection\r\n"];
$port = serve('127.0.0.1', $lists);
$f = ftp_connect('127.0.0.1', $port, 1);
attempt(fn() => ftp_mlsd($f, '.'));
attempt(fn() => ftp_rawlist($f, 'x', true));
attempt(fn() => ftp_rawlist($f, 'x'));

echo "-- streams that throw, and connections left open\n";
class Sink {
    public $context;
    static $do;
    function stream_open() { return true; }
    function stream_write($d) { return (self::$do)($d); }
    function stream_eof() { return false; }
    function stream_read($n) { return (self::$do)($n); }
    function stream_close() { echo "  closed\n"; }
}
stream_wrapper_register('sink', 'Sink');
// (A transfer that fails leaves the server's last answer unread, so each has
// its own server.)
function fresh() { $f = ftp_connect('127.0.0.1', serve('127.0.0.1', []), 5); ftp_login($f, 'me', 'secret'); ftp_pasv($f, true); return $f; }
Sink::$do = fn() => throw new Exception('from the stream');
$f = fresh();
attempt(fn() => ftp_get($f, 'sink://a', 'a'));
$f = fresh();
attempt(fn() => ftp_put($f, 'b', 'sink://a'));
Sink::$do = fn($d) => 1;
$f = fresh();
attempt(fn() => ftp_get($f, 'sink://a', 'a'));
$f = fresh();
Sink::$do = function ($d) use ($f) { attempt(fn() => ftp_nlist($f, '.')); attempt(fn() => ftp_close($f)); return strlen($d); };
attempt(fn() => ftp_get($f, 'sink://a', 'a'));
Sink::$do = fn($d) => strlen($d);
$f = fresh();
attempt(fn() => ftp_nb_get($f, 'sink://a', 'big'));
unset($f); // the stream closes with the connection
echo "freed\n";

echo "-- servers that go away\n";
foreach (["", "421 busy\r\n", "220 ok\r\n"] as $hello) {
    $port = serve('127.0.0.1', ['hello' => $hello, 'USER' => fn() => false, ...($hello === '' ? ['X' => 1] : [])]);
    if ($hello === '') { posix_kill(end($pids), SIGKILL); usleep(100000); }
    $f = @ftp_connect('127.0.0.1', $port, 1);
    if ($f) { attempt(fn() => ftp_login($f, 'a', 'b')); attempt(fn() => ftp_close($f)); } else { var_dump($f); }
}
attempt(fn() => ftp_connect('127.0.0.1', 1, 1));
attempt(fn() => ftp_connect('127.0.0.1', 21, 0));
attempt(fn() => ftp_ssl_connect('no.such.host.invalid', 21, 1) || 1);

echo "-- TLS refused\n";
$port = serve('127.0.0.1', ['AUTH' => "500 no\r\n"]);
$f = ftp_ssl_connect('127.0.0.1', $port, 5);
attempt(fn() => ftp_login($f, 'me', 'secret'));
$port = serve('127.0.0.1', ['PROT' => "536 no\r\n"], $cert);
$f = ftp_ssl_connect('127.0.0.1', $port, 5);
attempt(fn() => ftp_login($f, 'me', 'secret'));
attempt(fn() => ftp_nlist($f, '.'));
ftp_close($f);

echo "-- nobody listens where the server says\n";
$closed = stream_socket_server('tcp://127.0.0.1:0');
$n = (int) substr(strrchr(stream_socket_get_name($closed, false), ':'), 1);
fclose($closed);
$f = ftp_connect('127.0.0.1', serve('127.0.0.1', ['PASV' => '227 (127,0,0,1,' . ($n >> 8) . ',' . ($n & 255) . ")\r\n"]), 5);
ftp_login($f, 'me', 'secret');
ftp_pasv($f, true);
attempt(fn() => ftp_nlist($f, '.'));
attempt(fn() => ftp_fget($f, mem(), 'a'));

echo "-- freed while TLS is on, and the server says no goodbye\n";
function connected() { global $cert; $f = ftp_ssl_connect('127.0.0.1', serve('127.0.0.1', ['cut' => 1], $cert), 5); ftp_login($f, 'me', 'secret'); return $f; }
function release() { $f = connected(); echo "leaving\n"; }
release();
$f = connected();
$f = null;
$f = connected();
attempt(fn() => ftp_nb_get($f, "/nonexistent/dir\0b", 'a')); // (the name ends at the NUL)
attempt(fn() => ftp_nb_get($f, "\0b", 'a'));
unset($f);
echo "freed\n";

foreach ($pids as $pid) { posix_kill($pid, SIGKILL); pcntl_waitpid($pid, $status); }
unlink($cert);
