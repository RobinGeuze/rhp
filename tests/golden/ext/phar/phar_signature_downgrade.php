<?php
// A phar with a public key next to it must be signed with openssl: a keyless
// hash is refused (8.5.14), as is a broken one.
$dir = realpath(sys_get_temp_dir()) . '/rhp_golden_phar_downgrade_' . getmypid();
@mkdir($dir);
function build(string $algo, int $type): string {
    $stub = "<?php __HALT_COMPILER(); ?>\r\n";
    $body = 'hello';
    $entry = pack('V', 5) . 'a.txt' . pack('VVVVVV', 5, 1700000000, 5, crc32($body), 0644, 0);
    $man = pack('V', 1) . "\x11\x00" . pack('V', 0x10000) . pack('V', 0) . pack('V', 0) . $entry;
    $data = $stub . pack('V', strlen($man)) . $man . $body;
    return $data . hash($algo, $data, true) . pack('V', $type) . 'GBMB';
}
function load(string $f): void {
    try {
        var_dump(Phar::loadPhar($f, basename($f)), file_get_contents("phar://$f/a.txt"));
    } catch (Exception $e) {
        echo get_class($e), ': ', str_replace(dirname($f), '~', $e->getMessage()), "\n";
    }
}
foreach (['md5' => 1, 'sha1' => 2, 'sha256' => 3, 'sha512' => 4] as $algo => $type) {
    $data = build($algo, $type);
    file_put_contents("$dir/ok_$algo.phar", $data);
    load("$dir/ok_$algo.phar");
    file_put_contents("$dir/key_$algo.phar", $data);
    file_put_contents("$dir/key_$algo.phar.pubkey", 'any');
    load("$dir/key_$algo.phar");
    $data[strlen($data) - 9] = ~$data[strlen($data) - 9];
    file_put_contents("$dir/broken_$algo.phar", $data);
    load("$dir/broken_$algo.phar");
}
array_map('unlink', glob("$dir/*"));
rmdir($dir);
