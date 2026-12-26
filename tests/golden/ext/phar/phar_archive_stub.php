<?php
// A file with .phar in its name that is an archive runs the archive's stub; names
// are looked up in the directory of the first file that ran from it; mungServer().
umask(022);
$d = sys_get_temp_dir() . '/rhp_phar_stub_' . getmypid();
mkdir($d);
chdir($d);
$real = realpath($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace([$real, $d, __DIR__], ['DIR', 'DIR', 'HERE'], $s));
set_include_path('.');
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
$entry = fn($name, $text) => substr_replace($h = str_pad(pack('a100a8a8a8a12a12A8a1a100a6a2', $name, '0000644', '', '', sprintf('%011o', strlen($text)), '00000000000', '', '0', '', 'ustar', '00'), 512, "\0"), sprintf('%06o', array_sum(unpack('C*', $h))) . "\0 ", 148, 8)
    . str_pad($text, (int) ceil(strlen($text) / 512) * 512, "\0");
$tar = function (array $files) use ($entry) {
    $all = implode('', array_map($entry, array_keys($files), $files));
    return $all . $entry('.phar/signature.bin', pack('VV', Phar::SHA1, 20) . sha1($all, true)) . str_repeat("\0", 1024);
};
$files = [
    '.phar/stub.php' => '<?php echo __FILE__, " ", __LINE__, " $mine\n"; Phar::mapPhar("app"); $r = include "phar://app/src/main.php"; return [$r, $v]; __HALT_COMPILER();',
    'src/main.php' => '<?php $v = "set"; include "./near.php"; include "../far.php"; include_once "./near.php"; include_once "./near.php"; include "./gone.php"; echo stream_resolve_include_path("./near.php"), "\n"; return "main";',
    'src/near.php' => '<?php echo "src/near $v\n";',
    'far.php' => '<?php echo "far\n"; debug_print_backtrace(0, 1);',
];
$mine = 'scope';
file_put_contents('app.phar.tar', $tar($files));
var_dump(include $real . '/app.phar.tar');
print_r(get_included_files());

echo "-- compressed as a whole\n";
unset($files['.phar/stub.php']);
file_put_contents('two.phar.tar.gz', gzencode($tar(['.phar/stub.php' => '<?php echo "two\n"; return 2; __HALT_COMPILER();'] + $files)));
var_dump(include $real . '/two.phar.tar.gz');

echo "-- without a stub\n";
file_put_contents('none.phar.tar', $tar(['a.txt' => 'text']));
var_dump(strlen((function () use ($real) { ob_start(); include $real . '/none.phar.tar'; return str_replace($real, 'DIR', ob_get_clean()); })()));
file_put_contents('plain.phar.php', '<?php return "no archive";');
var_dump(include $real . '/plain.phar.php');

echo "-- mungServer, webPhar\n";
foreach ([[], range(1, 5), [1], ['PATH_INFO'], ['PHP_SELF', 'REQUEST_URI', 'SCRIPT_NAME', 'SCRIPT_FILENAME']] as $names) {
    try {
        var_dump(Phar::mungServer($names));
    } catch (PharException $e) {
        echo $e->getMessage(), "\n";
    }
}
foreach ([[], ['a', 'b', 'c', [], 'no_such_function'], ['a', 'b', 'c', 'd']] as $args) {
    try {
        Phar::webPhar(...$args);
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}

echo "-- spl_autoload runs a file in the scope of its caller\n";
file_put_contents('loaded.php', '<?php class Loaded {} echo $local, "\n"; debug_print_backtrace();');
set_include_path($real);
(function () {
    $local = 'local';
    spl_autoload('Loaded');
})();
