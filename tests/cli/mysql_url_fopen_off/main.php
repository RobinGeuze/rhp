<?php
// The files a MySQL server asks for, the directory it may ask them from and its
// key, with allow_url_fopen=0. A forked child plays the server.
error_reporting(E_ALL);
set_error_handler(function (int $no, string $message): bool {
    echo "[$no] $message\n";
    return true;
});
mysqli_report(MYSQLI_REPORT_OFF);

function packet(int $sequence, string $p): string
{
    return substr(pack('V', strlen($p)), 0, 3) . chr($sequence) . $p;
}

function skip_packet($s): void
{
    if (strlen($header = (string) stream_get_contents($s, 4)) === 4) {
        $length = unpack('V', substr($header, 0, 3) . "\0")[1];
        $length && stream_get_contents($s, $length);
    }
}

const OK = "\0\0\0\x02\0\0\0";
$files = ['data:,x', 'nowrap://x', 'http://127.0.0.1:1/', 'ftp://127.0.0.1:1/', 'compress.zlib://data:,x', 'php://memory'];

$server = stream_socket_server('tcp://127.0.0.1:0');
$port = (int) substr(strrchr(stream_socket_get_name($server, false), ':'), 1);
$pid = pcntl_fork();
if ($pid === 0) {
    foreach (['infile', 'directory', 'key'] as $what) {
        foreach ($files as $file) {
            $s = stream_socket_accept($server, 20);
            $method = $what === 'key' ? 'caching_sha2_password' : 'mysql_native_password';
            fwrite($s, packet(0, "\x0A8.4.13\0\x07\0\0\0abcdefgh\0\xDF\xF7\x2D\x02\0\x08\0\x15"
                . str_repeat("\0", 10) . "ijklmnopqrst\0$method\0"));
            skip_packet($s);
            if ($what === 'key') {
                fwrite($s, packet(2, "\x01\x04")); // send the password under the key
            } else {
                fwrite($s, packet(2, OK));
                skip_packet($s);
                fwrite($s, packet(1, "\xFB" . ($what === 'infile' ? $file : '/nonexistent')));
                skip_packet($s);
                fwrite($s, packet(3, OK));
            }
            stream_socket_shutdown($s, STREAM_SHUT_WR);
            stream_get_contents($s);
            fclose($s);
        }
    }
    posix_kill(posix_getpid(), SIGKILL); // no shutdown of the copied request
}
fclose($server);

$last = (int) fopen('php://memory', 'r');
foreach (['infile', 'directory', 'key'] as $what) {
    foreach ($files as $file) {
        echo "== $what $file\n";
        $m = mysqli_init();
        match ($what) {
            'infile' => $m->options(MYSQLI_OPT_LOCAL_INFILE, true),
            'directory' => $m->options(MYSQLI_OPT_LOAD_DATA_LOCAL_DIR, $file),
            'key' => $m->options(MYSQLI_SERVER_PUBLIC_KEY, $file),
        };
        if ($m->real_connect('127.0.0.1', 'user', 'secret', '', $port)) {
            var_dump($m->query('LOAD'));
            echo $m->errno, ' ', $m->error, "\n";
        } else {
            echo $m->connect_errno, ' ', $m->connect_error, "\n";
        }
        unset($m);
        $id = (int) fopen('php://memory', 'r');
        echo $id - $last, " resources\n";
        $last = $id;
    }
}
pcntl_waitpid($pid, $status);
