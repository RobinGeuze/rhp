<?php
// Neither phar:// (phar.readonly on) nor glob:// opens a file for writing:
// the open fails with php's reason, and nothing reports success.
set_error_handler(function (int $no, string $msg): bool {
    echo "  [$no] ", str_replace(getcwd(), 'DIR', $msg), "\n";
    return true;
});

// A native phar with a SHA-1 signature: stub, manifest, data, signature.
function build_phar(array $files): string {
    $stub = "<?php __HALT_COMPILER(); ?>\r\n";
    $entries = $data = '';
    foreach ($files as $name => $body) {
        $entries .= pack('V', strlen($name)) . $name
            . pack('VVVVVV', strlen($body), 1700000000, strlen($body), crc32($body), 0644, 0);
        $data .= $body;
    }
    $manifest = pack('V', count($files)) . "\x11\x10" . pack('VVV', 0x10000, 0, 0) . $entries;
    $phar = $stub . pack('V', strlen($manifest)) . $manifest . $data;
    return $phar . sha1($phar, true) . pack('V', 2) . 'GBMB';
}

$dir = sys_get_temp_dir() . '/rhp_phar_write_' . bin2hex(random_bytes(6));
mkdir($dir);
$cwd = getcwd();
chdir($dir);
file_put_contents('a.phar', build_phar(['f.txt' => 'text', 'd/g.txt' => 'more']));
file_put_contents('bad.phar', 'not a phar');
file_put_contents('long.phar', str_repeat('not a phar', 10));
$before = md5_file('a.phar');

$urls = ['phar://a.phar/f.txt', 'phar://a.phar/new', 'phar://no.phar/x', 'phar://', 'phar://x', 'glob://*', 'glob://x'];
foreach ($urls as $url) {
    foreach (['w', 'a', 'x', 'c', 'r+', 'w+', 'rb'] as $mode) {
        if ($url === 'phar://a.phar/f.txt' && ($mode === 'x' || $mode === 'c')) {
            continue;
        }
        echo "$url $mode\n";
        var_dump(is_resource(fopen($url, $mode)));
    }
    echo "$url put\n";
    var_dump(file_put_contents($url, 'y'));
}

echo "reading\n";
foreach (['phar://a.phar/f.txt', 'phar://a.phar/none', 'phar://a.phar', 'phar://a.phar/', 'phar://bad.phar/x', 'phar://long.phar/x', 'phar://no.phar/x'] as $url) {
    echo "$url\n";
    var_dump(file_get_contents($url));
    var_dump(file($url));
}
var_dump($before === md5_file('a.phar'));
echo implode(' ', array_map(basename(...), glob('*'))), "\n";
array_map(unlink(...), glob('*'));
chdir($cwd);
rmdir($dir);
