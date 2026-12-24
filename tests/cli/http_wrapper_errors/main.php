<?php
// The http wrapper's php 8.6 errors and headers, against a child process
// that serves one canned response per connection and sends back what it got.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
$server = stream_socket_server('tcp://127.0.0.1:0');
$address = stream_socket_get_name($server, false);
$pid = pcntl_fork();
if ($pid === 0) {
    while ($c = stream_socket_accept($server, 20)) {
        $request = '';
        while (($line = fgets($c)) !== false && rtrim($line) !== '') {
            $request .= str_replace("\0", '\0', $line);
        }
        $status = str_contains($request, '/missing') ? '404 Not Found' : '200 OK';
        $body = preg_replace('/^Host: .*\R/m', '', $request);
        fwrite($c, "HTTP/1.0 $status\r\nContent-Length: " . strlen($body) . "\r\n\r\n$body");
        fclose($c);
        if (str_contains($request, '/quit')) {
            break;
        }
    }
    exit(0);
}
fclose($server);
function show(string $title, callable $f): void
{
    global $address;
    echo "== $title\n";
    $r = str_replace($address, 'ADDR', var_export($f(), true));
    echo strtr($r, ["\r" => '']), "\n";
}
$url = "http://$address/";
show('from', function () use ($url) {
    ini_set('from', "me@a.test\r\nX-Injected: 1");
    return file_get_contents($url);
});
show('php://filter', function () use ($url) {
    return [
        file_get_contents("php://filter/read=string.toupper/resource=$url"),
        file_get_contents("php://filter/read=string.toupper/resource={$url}missing"),
    ];
});
show('user_agent', function () use ($url) {
    ini_set('from', "\nX-Injected: 1");
    ini_set('user_agent', "agent\nX-Injected: 2");
    return file_get_contents($url);
});
show('nul', function () use ($url) {
    ini_set('from', "a\0b");
    ini_set('user_agent', "c\0d");
    return file_get_contents($url);
});
show('context user_agent', function () use ($url) {
    ini_set('from', '');
    return file_get_contents($url, false, stream_context_create(['http' => ['user_agent' => "x\r\ny"]]));
});
show('content without a type', function () use ($url) {
    return file_get_contents($url, false, stream_context_create(['http' => ['method' => 'POST', 'content' => 'a=1']]));
});
show('failure after it', function () use ($url) {
    return file_get_contents($url . 'missing', false, stream_context_create(['http' => ['method' => 'POST', 'content' => 'a=1']]));
});
$exceptions = stream_context_create(['stream' => ['error_mode' => StreamErrorMode::Exception]]);
show('codes', function () use ($url, $exceptions) {
    foreach (["{$url}missing" => 'r', $url => 'w', 'http://' => 'r', 'http://127.0.0.1:1/' => 'r'] as $u => $mode) {
        try {
            fopen($u, $mode, false, $exceptions);
        } catch (StreamException $e) {
            echo $e->getMessage(), "\n";
            foreach ($e->getErrors() as $s) {
                echo '  ', $s->code->name, ' ', $s->wrapperName, ' ', $s->message, "\n";
            }
        }
    }
});
show('get_headers', function () use ($url, $exceptions) {
    return get_headers("{$url}missing", false, stream_context_create(['http' => ['method' => 'POST', 'content' => 'a=1']]))[0];
});
@file_get_contents($url . 'quit');
pcntl_waitpid($pid, $status);
