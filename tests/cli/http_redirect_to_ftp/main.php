<?php
// An http redirect to an ftp server.
function serve($s, callable $f, int $n): never {
    for ($i = 0; $i < $n; $i++) {
        $c = stream_socket_accept($s);
        $f($c);
        fclose($c);
    }
    exit;
}
$web = stream_socket_server('tcp://127.0.0.1:0');
$w = stream_socket_get_name($web, false);
$ftp = stream_socket_server('tcp://127.0.0.1:0');
$f = stream_socket_get_name($ftp, false);
$pids = [];
if (!($pids[] = pcntl_fork())) {
    serve($web, function ($c) use ($f) {
        $first = fgets($c);
        while (($l = fgets($c)) !== false && trim($l) !== '');
        $to = str_contains($first, 'closed') ? '127.0.0.1:1' : $f;
        fwrite($c, "HTTP/1.1 302 R\r\nLocation: ftp://$to/x.txt\r\nContent-Length: 0\r\n\r\n");
    }, 3);
}
if (!($pids[] = pcntl_fork())) {
    serve($ftp, function ($c) {
        fwrite($c, "220 hi\r\n");
        $data = null;
        while (($l = fgets($c)) !== false) {
            switch (strtok(trim($l), ' ')) {
                case 'USER': fwrite($c, "331 ok\r\n"); break;
                case 'PASS': fwrite($c, "230 ok\r\n"); break;
                case 'TYPE': fwrite($c, "200 ok\r\n"); break;
                case 'SIZE': fwrite($c, "213 8\r\n"); break;
                case 'EPSV':
                    $data = stream_socket_server('tcp://127.0.0.1:0');
                    fwrite($c, '229 ok (|||' . explode(':', stream_socket_get_name($data, false))[1] . "|)\r\n");
                    break;
                case 'RETR':
                    fwrite($c, "150 go\r\n");
                    $d = stream_socket_accept($data);
                    fwrite($d, 'from ftp');
                    fclose($d);
                    fwrite($c, "226 done\r\n");
                    return; // (php sends no QUIT after a redirect)
                default: fwrite($c, "500 no\r\n");
            }
        }
    }, 2);
}
set_error_handler(fn($n, $m) => print("[$n] $m\n"));
var_dump(file_get_contents("http://$w/"));
$h = fopen("http://$w/", 'r');
var_dump(stream_get_contents($h), http_get_last_response_headers()[0]);
fclose($h);
var_dump(file_get_contents("http://$w/closed"));
foreach ($pids as $pid) {
    pcntl_waitpid($pid, $status);
}
