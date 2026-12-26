<?php
// A file that does not fit leaves the old archive as it was.
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_limits_' . getmypid();
mkdir($d);
chdir($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace($d, 'DIR', $s));
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
pcntl_signal(SIGXFSZ, SIG_IGN);
posix_setrlimit(POSIX_RLIMIT_FSIZE, 50000, 50000);
foreach (['a.phar', 'a.phar.tar', 'a.phar.zip', 'a.tar', 'a.zip'] as $name) {
    echo "== $name\n";
    $class = str_contains($name, 'phar') ? 'Phar' : 'PharData';
    $p = new $class($name);
    $p['zero'] = str_repeat('0', 20000);
    $p['one'] = str_repeat('1', 20000);
    $old = md5_file($name);
    // one entry that the archive has no room for, and one that is too large
    foreach (['two' => 20000, 'three' => 60000] as $entry => $size) {
        try {
            $p[$entry] = str_repeat('2', $size);
        } catch (Exception $e) {
            echo $e::class, ': ', $e->getMessage(), "\n";
        }
        var_dump(md5_file($name) === $old);
    }
    copy($name, "copy.$name");
    $q = new $class("copy.$name");
    var_dump(count($q), strlen($q['one']->getContent()));
}
echo "== a handle\n";
$p = new Phar('h.phar');
$p['o'] = 'o';
$h = fopen("phar://$d/h.phar/n", 'w');
var_dump(fwrite($h, str_repeat('x', 30000)), fwrite($h, str_repeat('x', 30000)), fwrite($h, 'yy'), ftell($h), fclose($h));
var_dump(strlen(file_get_contents("phar://$d/h.phar/n")));
$h = fopen("phar://$d/h.phar/n", 'r');
var_dump(fwrite($h, 'read only'), fclose($h));
