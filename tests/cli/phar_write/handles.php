<?php
// Handles of entries that go away, names with a slash at the end, and an
// include of a damaged entry.
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_handles_' . getmypid();
mkdir($d);
chdir($d);
set_include_path('.');
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace($d, 'DIR', $s));
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
foreach (['a.phar', 'a.phar.tar', 'a.phar.zip'] as $name) {
    echo "== $name\n";
    $p = new Phar($name);
    $p['x'] = 'some text';
    $h = fopen("phar://$d/$name/x", 'r');
    unset($p['x']);
    var_dump(rewind($h), fseek($h, 4), fread($h, 4), feof($h), fclose($h));
    $p['dir/'] = 'a file';
    try {
        $p->extractTo("out_$name");
    } catch (PharException $e) {
        echo $e->getMessage(), "\n";
    }
}
$p = new Phar('gz.phar');
$p['i.php'] = str_repeat('<?php echo "packed"; ?>', 9);
$p->setSignatureAlgorithm(Phar::MD5);
$p->compressFiles(Phar::GZ);
$packed = gzdeflate(str_repeat('<?php echo "packed"; ?>', 9));
unset($p);
$data = str_replace($packed, str_repeat("\xff", strlen($packed)), file_get_contents('gz.phar'));
$data = substr($data, 0, -24);
file_put_contents('bad.phar', $data . md5($data, true) . pack('V', 1) . 'GBMB');
var_dump(include "phar://$d/bad.phar/i.php");
