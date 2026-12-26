<?php
// What phar:// opens and lists: entries with modes that only sound like
// writing, directories the manifest names, archives by their extension, and
// tar archives.
set_error_handler(function (int $no, string $msg): bool {
    echo "  [$no] ", str_replace(realpath('.') . '/', '', $msg), "\n";
    return true;
});

function build_phar(array $files): string {
    $stub = "<?php __HALT_COMPILER(); ?>\r\n";
    $entries = $data = '';
    foreach ($files as $name => $body) {
        $entries .= pack('V', strlen($name)) . $name
            . pack('VVVVVV', strlen($body), 1700000000, strlen($body), crc32($body), str_ends_with($name, '/') ? 0755 : 0644, 0);
        $data .= $body;
    }
    $manifest = pack('V', count($files)) . "\x11\x10" . pack('VVV', 0x10000, 0, 0) . $entries;
    $phar = $stub . pack('V', strlen($manifest)) . $manifest . $data;
    return $phar . sha1($phar, true) . pack('V', 2) . 'GBMB';
}

$cwd = getcwd();
$dir = sys_get_temp_dir() . '/rhp_phar_entries_' . getmypid();
mkdir($dir);
chdir($dir);
$phar = build_phar(['f.txt' => "one\ntwo\n", 'd/g.php' => '<?php return "included";', 'empty/' => '', 'd/none/' => '']);
file_put_contents('a.phar', $phar);
file_put_contents('noext', $phar);
file_put_contents('stub.phar', '<?php __HALT_COMPILER(); ?>');

echo "modes\n";
foreach (['x', 'c', 'xb', 'c+', 'rb+', '', 'z'] as $mode) {
    foreach (['f.txt', 'empty', 'new'] as $entry) {
        $h = fopen("phar://a.phar/$entry", $mode);
        echo "$entry '$mode': ";
        echo $h ? json_encode([fgets($h), ftell($h), fseek($h, -2, SEEK_END), fread($h, 9), feof($h), fseek($h, 99), fstat($h)['size']]) : 'none', "\n";
    }
}
echo "a query\n";
var_dump(file_get_contents('phar://a.phar/f.txt?x=1'), file_exists('phar://a.phar/f.txt?x=1'), include 'phar://a.phar/d/g.php?q');
var_dump(file_get_contents('phar://a.phar/f*t'));

echo "directories\n";
foreach (['', '/', '/empty', '/d', '/d/none', '/none'] as $d) {
    $url = "phar://a.phar$d";
    echo "'$d' ", json_encode([is_dir($url), is_file($url), file_exists($url)]), "\n";
    if (is_dir($url)) {
        echo '  ', decoct(fileperms($url)), ' ', filemtime($url), ' ', json_encode(scandir($url)), "\n";
    }
}

echo "no extension\n";
var_dump(file_get_contents('phar://noext/f.txt'), file_exists('phar://noext/f.txt'));
var_dump(file_get_contents('phar://stub.phar/f.txt'));

echo "tar archives\n";
$p = new PharData('t.tar');
$p['a.txt'] = 'first';
$p['s/b.php'] = '<?php return __FILE__ === "phar://" . realpath("t.tar") . "/s/b.php";';
$p->addEmptyDir('void');
copy('t.tar', 'u.tar');
file_put_contents('v.tar.gz', gzencode(file_get_contents('t.tar')));
foreach (['t.tar', 'u.tar', 'v.tar.gz'] as $tar) {
    $h = fopen("phar://$tar/a.txt", 'r');
    echo $tar, ' ', json_encode([fread($h, 3), fread($h, 9), fstat($h)['size'], file_exists("phar://$tar/none"), is_dir("phar://$tar/void"), is_dir("phar://$tar/s"), scandir("phar://$tar/")]), "\n";
}
var_dump(include 'phar://t.tar/s/b.php', copy('phar://u.tar/a.txt', 'copied'), file_get_contents('copied'));
$p['a.txt'] = 'second';
var_dump(file_get_contents('phar://t.tar/a.txt'));
$q = new PharData('t.tar');
foreach (new RecursiveIteratorIterator($q) as $url => $file) {
    echo basename($url), ' ', $file->getSize(), ' ', strlen(file_get_contents($url)), "\n";
}

chdir($cwd);
array_map('unlink', glob("$dir/*"));
rmdir($dir);
