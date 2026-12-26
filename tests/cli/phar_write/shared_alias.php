<?php
// Phar::mapPhar() with an alias another archive has. Whether the file halts
// the compiler is asked of the stub: the bytes before it in a tar or zip
// archive (names, times, checksums, other files) are not PHP code.
$d = realpath(sys_get_temp_dir()) . '/rhp_phar_alias_' . getmypid();
mkdir($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
foreach (['zip', 'tar'] as $ext) {
    foreach (["'", '"', '/*', '`', '#'] as $i => $open) {
        $f = "$d/$i.phar.$ext";
        $p = new Phar($f);
        $p['a.txt'] = "<?php $open";
        $p['main.php'] = '<?php echo basename(Phar::running(false)), "\n";';
        $p->setStub('<?php Phar::mapPhar("same.phar"); require "phar://" . __FILE__ . "/main.php"; __HALT_COMPILER();');
        unset($p);
        echo "$ext $open ";
        try {
            include $f;
        } catch (Exception $e) {
            echo get_class($e), ': ', str_replace($d, 'DIR', $e->getMessage()), "\n";
        }
    }
}
