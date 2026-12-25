<?php
// file_put_contents() to an ftp server, by the kind of its data.
$srv = stream_socket_server('tcp://127.0.0.1:0');
$u = 'ftp://' . stream_socket_get_name($srv, false) . '/a.txt';
$log = stream_socket_pair(STREAM_PF_UNIX, STREAM_SOCK_STREAM, 0);
if (!($pid = pcntl_fork())) {
    for ($i = 0; $i < 7; $i++) {
        $c = stream_socket_accept($srv);
        fwrite($c, "220 hi\r\n");
        while (($l = fgets($c)) !== false) {
            switch (strtok(trim($l), ' ')) {
                case 'USER': fwrite($c, "230 ok\r\n"); break;
                case 'TYPE': fwrite($c, "200 ok\r\n"); break;
                case 'SIZE': fwrite($c, $i == 6 ? "213 3\r\n" : "550 no\r\n"); break;
                case 'EPSV':
                    $data = stream_socket_server('tcp://127.0.0.1:0');
                    fwrite($c, '229 ok (|||' . explode(':', stream_socket_get_name($data, false))[1] . "|)\r\n");
                    break;
                case 'STOR':
                case 'APPE':
                    fwrite($c, "150 go\r\n");
                    $d = stream_socket_accept($data);
                    $got = stream_get_contents($d);
                    fclose($d);
                    fwrite($log[1], trim($l) . ' ' . strlen($got) . ' ' . md5($got) . "\n");
                    fwrite($c, "226 done\r\n");
                    break;
                case 'QUIT': @fwrite($c, "221 bye\r\n"); break 2;
                default: fwrite($c, "500 no\r\n");
            }
        }
        fclose($c);
    }
    exit;
}
fclose($srv);
set_error_handler(fn($n, $m) => print("[$n] " . preg_replace('/:\d+/', ':PORT', $m) . "\n"));
$show = function ($result) use ($log) {
    var_dump($result);
    echo fgets($log[0]);
};
$show(file_put_contents($u, 'dat'));
$show(file_put_contents($u, str_repeat('0123456789', 30000)));
$show(file_put_contents($u, ['a', 'bc', 1]));
$memory = fopen('php://memory', 'w+');
fwrite($memory, 'from a stream');
rewind($memory);
$show(file_put_contents($u, $memory));
$show(file_put_contents($u, 'more', FILE_APPEND));
$show(file_put_contents($u, ''));
// The file exists.
var_dump(file_put_contents($u, 'dat'));
// http takes no uploads.
var_dump(file_put_contents('http://127.0.0.1:1/', 'dat'));
pcntl_waitpid($pid, $status);
