<?php
// Entries and the phar's stub through include, include_path and streams.
function build_phar(array $files, string $stub): string
{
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
$dir = sys_get_temp_dir() . '/rhp_phar_inc_' . getmypid();
mkdir($dir);
set_error_handler(function ($n, $m) use ($dir) {
    echo "  [$n] ", str_replace([realpath($dir), $dir], 'DIR', $m), "\n";
    return true;
});
file_put_contents("$dir/a.phar", build_phar([
    'one.txt' => "phar one\nphar two\n",
    'rhp_i.php' => "<?php echo substr(__FILE__, -17), \"\\n\"; include 'rhp_j.php'; return 3;",
    'rhp_j.php' => '<?php echo substr(__DIR__, -7), "\n";',
    'd/one.txt' => 'deep',
], "<?php echo 'stub ', basename(__FILE__), ' ', __LINE__, \"\\n\"; return 5; __HALT_COMPILER(); ?>\r\n"));
$p = "phar://$dir/a.phar";
echo "== include_path\n";
foreach ([$p, ".:$p", "$p/d", "$p:."] as $ip) {
    set_include_path($ip);
    var_dump(@include 'rhp_i.php', @include_once 'rhp_i.php', file_get_contents('one.txt', true));
}
restore_error_handler();
echo "== the phar itself\n";
var_dump(include $p, include "$p/", include "PHAR://$dir/a.phar");
var_dump(include_once $p, include_once $p);
var_dump(md5(highlight_file($p, true)), php_strip_whitespace($p));
echo "== entries are read only here\n";
set_error_handler(function ($n, $m) use ($dir) {
    echo "  [$n] ", str_replace([realpath($dir), $dir], 'DIR', $m), "\n";
    return true;
});
$f = fopen("$p/one.txt", 'r');
var_dump(fwrite($f, 'abcdef'), ftell($f), fread($f, 100), feof($f));
var_dump(fseek($f, 100), ftell($f), fseek($f, 5, SEEK_END), ftell($f), fseek($f, -1), fseek($f, -4, SEEK_END));
var_dump(ftell($f), fgets($f), stream_get_meta_data($f)['eof'], fstat($f)['size']);
var_dump(file_get_contents("$p/one.txt", false, null, 5, 4), file_get_contents("$p/one.txt", false, null, 100));
fclose($f);
unlink("$dir/a.phar");
rmdir($dir);
