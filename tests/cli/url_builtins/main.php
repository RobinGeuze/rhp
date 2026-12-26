<?php
// Every builtin that opens a file takes a URL the way fopen() does: against
// a child process that serves an image, and 404 for anything else.
set_error_handler(function ($no, $msg) {
    global $address;
    if (str_starts_with($msg, 'simplexml_load_file(): ') && !preg_match('/Failed to open|find the wrapper/', $msg)) {
        return true; // libxml's own texts, which differ between its versions
    }
    echo "[$no] ", str_replace((string) $address, 'ADDR', $msg), "\n";
    return true;
});
$im = imagecreatetruecolor(3, 2);
ob_start();
imagepng($im);
$png = ob_get_clean();
$server = stream_socket_server('tcp://127.0.0.1:0');
$address = stream_socket_get_name($server, false);
$pid = pcntl_fork();
if ($pid === 0) {
    while ($c = stream_socket_accept($server, 20)) {
        $first = fgets($c);
        while (($line = fgets($c)) !== false && rtrim($line) !== '') {
        }
        [$status, $body] = str_contains($first, '/a.png') ? ['200 OK', $png] : ['404 Not Found', 'no'];
        fwrite($c, "HTTP/1.0 $status\r\nContent-Length: " . strlen($body) . "\r\n\r\n$body");
        fclose($c);
        if (str_contains($first, '/quit')) {
            break;
        }
    }
    exit(0);
}
fclose($server);
$calls = [
    'finfo_file' => fn($u) => finfo_file(finfo_open(FILEINFO_MIME_TYPE), $u),
    'finfo::file' => fn($u) => (new finfo(FILEINFO_MIME))->file($u),
    'mime_content_type' => mime_content_type(...),
    'imagecreatefrompng' => fn($u) => ($i = imagecreatefrompng($u)) ? imagesx($i) : $i,
    'imagecreatefromjpeg' => fn($u) => imagecreatefromjpeg($u),
    'getimagesize' => fn($u) => getimagesize($u)[3] ?? null,
    'exif_imagetype' => exif_imagetype(...),
    'exif_read_data' => exif_read_data(...),
    'exif_thumbnail' => exif_thumbnail(...),
    'md5_file' => md5_file(...),
    'simplexml_load_file' => simplexml_load_file(...),
    'stream_is_local' => stream_is_local(...),
];
foreach (["http://$address/a.png", "http://$address/none", 'foo://x/y'] as $url) {
    foreach ($calls as $name => $f) {
        echo '== ', $name, ' ', str_replace($address, 'ADDR', $url), "\n";
        $r = $f($url);
        echo $name === 'md5_file' && $r ? var_export($r === md5($png), true) : var_export($r, true), "\n";
    }
}
// These pass no context to the open, not even the default one; hash_file()
// passes the default one.
stream_context_set_default(['http' => ['ignore_errors' => true]]);
foreach (['md5_file', 'sha1_file', 'get_meta_tags', 'getimagesize', 'exif_imagetype', 'exif_read_data', 'imagecreatefrompng', 'hash_file'] as $f) {
    echo "== default context: $f\n";
    var_dump($f === 'hash_file' ? hash_file('md5', "http://$address/none") : $f("http://$address/none"));
}
@file_get_contents("http://$address/quit");
pcntl_waitpid($pid, $status);
ini_set('allow_url_fopen', '0');
echo "== error_log\n";
var_dump(error_log('x', 3, 'http://127.0.0.1:1/'));
