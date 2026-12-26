<?php
// The ftp wrapper's error codes, against a child process that plays the
// server.
$server = stream_socket_server('tcp://127.0.0.1:0');
$address = stream_socket_get_name($server, false);
$pid = pcntl_fork();
if ($pid === 0) {
    while ($c = stream_socket_accept($server, 20)) {
        $data = null;
        fwrite($c, "220 ready\r\n");
        while (($line = fgets($c)) !== false) {
            $line = rtrim($line);
            [$verb, $arg] = explode(' ', $line, 2) + [1 => ''];
            switch ($verb) {
                case 'USER':
                    fwrite($c, $arg === 'locked' ? "530 no\r\n" : "331 pass\r\n");
                    break;
                case 'PASS':
                    fwrite($c, str_contains($arg, "\n") || $arg === '' ? "230-pass [$arg]\r\n230 in\r\n" : "230 in\r\n");
                    break;
                case 'TYPE':
                    fwrite($c, "200 ok\r\n");
                    break;
                case 'SIZE':
                    fwrite($c, $arg === '/there' ? "213 4\r\n" : "550 none\r\n");
                    break;
                case 'EPSV':
                    $data = stream_socket_server('tcp://127.0.0.1:0');
                    fwrite($c, '229 ok (|||' . substr(strrchr(stream_socket_get_name($data, false), ':'), 1) . "|)\r\n");
                    break;
                case 'STOR':
                    $d = stream_socket_accept($data);
                    fwrite($c, "150 go\r\n");
                    stream_get_contents($d);
                    fwrite($c, "451 disk full\r\n");
                    break;
                case 'RNFR':
                    fwrite($c, $arg === '/there' ? "350 to?\r\n" : "550 no $verb $arg\r\n");
                    break;
                case 'QUIT':
                    fclose($c);
                    continue 3;
                default:
                    fwrite($c, "550 no $verb $arg\r\n");
            }
            if ($verb === 'DELE' && $arg === '/quit') {
                exit(0);
            }
        }
    }
    exit(0);
}
fclose($server);
$context = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Exception]]);
function attempt(string $title, callable $f): void
{
    global $address;
    echo "== $title\n";
    try {
        var_dump($f($GLOBALS['context']));
    } catch (StreamException $e) {
        foreach ($e->getErrors() as $s) {
            echo $s->code->name, ' ', $s->wrapperName, ' ', json_encode(str_replace($address, 'ADDR', $s->message)), "\n";
        }
    }
}
$url = "ftp://$address";
attempt('unlink', fn($c) => unlink("$url/a", $c));
attempt('rename', fn($c) => rename("$url/a", "$url/b", $c));
attempt('rename to', fn($c) => rename("$url/there", "$url/b", $c));
attempt('mkdir', fn($c) => mkdir("$url/a", 0777, false, $c));
attempt('mkdir recursive', fn($c) => mkdir("$url/a/b", 0777, true, $c));
attempt('rmdir', fn($c) => rmdir("$url/a", $c));
attempt('no login', fn($c) => unlink("ftp://locked@$address/a", $c));
attempt('no path', fn($c) => unlink($url, $c));
attempt('no server', fn($c) => rmdir('ftp://127.0.0.1:1/a', $c));
attempt('exists', fn($c) => fopen("$url/there", 'w', false, $c));
attempt('read', fn($c) => fopen("$url/a", 'r', false, $c));
attempt('mode', fn($c) => fopen("$url/a", 'r+', false, $c));
attempt('mode', fn($c) => fopen("$url/a", 'x', false, $c));
attempt('user', fn($c) => fopen("ftp://a%0ab@$address/a", 'r', false, $c));
attempt('opendir', fn($c) => opendir("$url/a", $c));
attempt('close', fn($c) => file_put_contents("$url/new", 'data', 0, $c));
attempt('close', function ($c) use ($url) {
    $f = fopen("$url/new", 'w', false, $c);
    fwrite($f, 'data');
    return fclose($f);
});
try {
    unlink("$url/quit", $context);
} catch (StreamException) {
}
pcntl_waitpid($pid, $status);
