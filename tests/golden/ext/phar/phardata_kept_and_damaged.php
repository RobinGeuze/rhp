<?php
// Metadata outlives an overwrite; damaged entries fail when they are read.
umask(022);
$d = sys_get_temp_dir() . '/rhp_phar_kept_' . getmypid();
mkdir($d);
chdir($d);
$real = realpath($d);
register_shutdown_function(function () use ($d) { exec('rm -rf ' . escapeshellarg($d)); });
ob_start(fn($s) => str_replace([$real, $d], 'DIR', $s));
set_error_handler(function ($n, $m) { echo "[$n] $m\n"; return true; });
$t = function ($n, $f) {
    echo "-- $n: ";
    try {
        echo json_encode($f(), JSON_UNESCAPED_SLASHES), "\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
};
foreach (['tar', 'zip'] as $x) {
    echo "== $x\n";
    $p = new PharData("m.$x");
    $p['m'] = 'old';
    $p['m']->setMetadata('M');
    $p['m'] = 'newer';
    $p->addFromString('m', 'newest');
    $t('metadata stays', fn() => [$p['m']->getMetadata(), $p['m']->getContent()]);
    copy("m.$x", "n.$x");
    $t('in the file', fn() => (new PharData("n.$x"))['m']->getMetadata());
    $long = implode('/', array_map(fn($c) => str_repeat($c, 200), ['d', 'e', 'f', 'g', 'h']));
    $t('long path', function () use ($p, $long) {
        foreach (range(1, 4) as $i) { $long .= "/$long"; }
        return strlen(explode('" to "', (function () use ($p, $long) { try { $p->extractTo($long); } catch (Exception $e) { return $e->getMessage(); } })())[0]);
    });
    $p->startBuffering();
    $p['buffered'] = 'b';
    $t('buffered', fn() => [file_get_contents("phar://m.$x/buffered"), $p['buffered']->getContent(), isset((new PharData("n.$x"))['buffered'])]);
    $p->stopBuffering();
    file_put_contents("short.$x", "PK\3\4 short");
    $t('short', fn() => new PharData("short.$x"));
}
// a zip archive with damage
$zip = function (array $files): string {
    $out = $dir = '';
    foreach ($files as [$name, $data, $crc, $size, $meta]) {
        $method = $size === null ? 0 : 8;
        $size ??= strlen($data);
        $h = pack('vvvvVVVvv', 0, $method, 0, 33, $crc, strlen($data), $size, strlen($name), 0);
        $dir .= "PK\1\2\0\0\0\0" . $h . pack('vvvVV', strlen($meta), 0, 0, 0, strlen($out)) . $name . $meta;
        $out .= "PK\3\4\0\0" . $h . $name . $data;
    }
    return $out . $dir . "PK\5\6\0\0\0\0" . pack('vvVVv', count($files), count($files), strlen($dir), strlen($out), 5) . 'a:1:{';
};
$good = gzdeflate('content');
file_put_contents('bad.zip', $zip([
    ['size', $good, crc32('content'), 9, ''],
    ['crc', $good, 1, 7, 'x:1'],
    ['data', "\xff\xff\xff", 1, 7, ''],
    ["nul\0name", 'n', crc32('n'), null, ''],
    ["byte\xff", $good, crc32('content'), 8, ''],
    ['b\\ad', 'n', crc32('n'), null, ''],
]));
$p = new PharData('bad.zip');
$t('archive metadata', fn() => $p->getMetadata());
$t('metadata', fn() => $p['crc']->getMetadata());
$t('options', fn() => $p['crc']->getMetadata(['max_depth' => -1]));
$t('options', fn() => $p->getMetadata(['allowed_classes' => 1]));
foreach (['size', 'crc', 'crc', 'data'] as $name) {
    $t($name, fn() => $p[$name]->getSize());
    $t($name, fn() => $p[$name]->getContent());
    $t($name, fn() => file_get_contents("phar://$d/bad.zip/$name"));
    $t($name, fn() => $p->extractTo('out', $name, true));
}
try { $p["byte\xff"]->getContent(); } catch (Exception $e) { echo bin2hex(strstr($e->getMessage(), '(')), "\n"; }
$t('compress', fn() => $p['data']->compress(Phar::BZ2));
$t('decompress', fn() => $p['size']->decompress());
$t('extracted', fn() => file_get_contents('out/crc'));
$t('nul', fn() => [$p->extractTo('out', "nul\0name"), file_get_contents('out/nul')]);
$t('iterate', function () use ($p, $d) { foreach (new PharData("$d/bad.zip") as $k => $v) { echo basename($k), ' '; } });
$t('scandir', fn() => count(scandir("phar://$d/bad.zip")));
$t('save', function () use ($p) { $p['new'] = '1'; return [count($p), $p['new']->getContent()]; });
// a tar with names that are not UTF-8
$entry = fn($name, $sum = 0, $type = '0', $link = '') => ($h = str_pad(pack('a100a8a8a8a12a12A8a1a100a6a2', $name, '0000644', '', '', '00000000000', '00000000000', '', $type, $link, 'ustar', '00'), 512, "\0"))
    ? substr_replace($h, sprintf('%06o', array_sum(unpack('C*', $h)) + $sum) . "\0 ", 148, 8) : '';
foreach (['sum' => $entry("n\xffm", 1), 'link' => $entry('l', 0, '1', "\xfe")] as $n => $h) {
    file_put_contents("$n.tar", $h . str_repeat("\0", 1024));
    try { new PharData("$n.tar"); } catch (Exception $e) { echo bin2hex(strrchr($e->getMessage(), '"') === '' ? '' : substr($e->getMessage(), strpos($e->getMessage(), 'corrupted'))), "\n"; }
}
