<?php
// A damaged tar is refused, not read up to the damage: the next write would
// lose what follows, and a broken signature entry would go unnoticed.
$dir = sys_get_temp_dir() . '/rhp_phardata_damaged_' . getmypid();
mkdir($dir);

function entry(string $name, string $data, string $type = '0', string $link = '', array $o = []): string {
    $h = str_pad($name, 100, "\0") . ($o['mode'] ?? '0000644') . "\0" . str_repeat("\0", 16)
        . ($o['size'] ?? sprintf('%011o', strlen($data))) . "\0" . sprintf('%011o', 1700000000) . "\0"
        . '        ' . $type . str_pad($link, 100, "\0") . (isset($o['old']) ? '' : "ustar\00000");
    $h = str_pad($h, 512, "\0");
    $sum = array_sum(array_map('ord', str_split($h))) + ($o['bad'] ?? 0);
    $h = substr_replace($h, sprintf('%07o', $sum) . "\0", 148, 8);
    return $h . str_pad($data, (int) (ceil(strlen($data) / 512) * 512), "\0");
}
// Name, type flag, link, mode and size of each header.
function headers(string $tar): string {
    $list = [];
    for ($at = 0; $at < strlen($tar) && $tar[$at] !== "\0"; $at += 512 + (int) (ceil($size / 512) * 512)) {
        $size = octdec(substr($tar, $at + 124, 11));
        $link = rtrim(substr($tar, $at + 157, 100), "\0");
        $list[] = rtrim(substr($tar, $at, 100), "\0") . ':' . $tar[$at + 156] . ':'
            . ($link === '' ? '' : "$link:") . substr($tar, $at + 100, 7) . ':' . $size;
    }
    return implode(' ', $list);
}
function open(string $label, string $data, string $ext = 'tar'): void {
    global $dir;
    static $n = 0;
    $file = "$dir/" . ++$n . ".$ext";
    file_put_contents($file, $data);
    echo "-- $label: ";
    try {
        $p = new PharData($file);
        echo count($p);
        foreach ($p as $name => $entry) {
            echo ' ', basename($name), '=', $entry->isDir() ? 'dir' : json_encode($entry->getContent());
        }
        $p['zz'] = 'new';
        $raw = file_get_contents($file);
        echo "\n   ", headers($ext === 'tar.gz' ? gzdecode($raw) : $raw), "\n";
    } catch (Throwable $e) {
        echo get_class($e), ': ', str_replace(realpath($dir) . '/', '', $e->getMessage()), "\n";
        echo md5_file($file) === md5($data) ? '' : "   the file was changed\n";
    }
}

$a = entry('a.txt', 'hello');
$b = entry('d/b.txt', 'bbb');
$end = str_repeat("\0", 1024);
open('sound', $a . $b . $end);
open('no closing blocks', $a . $b);
open('bad checksum of the first', entry('a.txt', 'hello', '0', '', ['bad' => 1]) . $b . $end);
open('bad checksum of the second', $a . entry('d/b.txt', 'bbb', '0', '', ['bad' => 1]) . $end);
foreach ([3, 511, 512, 600, 1024, 1100] as $cut) {
    open("cut by $cut", substr($a . $b, 0, -$cut));
}
open('cut in the closing blocks', substr($a . $b . $end, 0, -1000));
$sig = pack('VV', 3, 32) . hash('sha256', $a . $b, true);
open('signed', $a . $b . entry('.phar/signature.bin', $sig) . $end);
open('bad checksum of the signature, content changed', str_replace('hello', 'jello', $a . $b)
    . entry('.phar/signature.bin', $sig, '0', '', ['bad' => 1]) . $end);
open('size that is no octal number', $a . entry('q', '', '0', '', ['size' => '0000000008 ']) . $end);
open('binary size', $a . entry('q', '', '0', '', ['size' => "\x80" . str_repeat("\0", 9) . "\x05"]) . $end);
open('size past the end', $a . entry('q', '', '0', '', ['size' => '00000010000']) . $end);
open('gz, damaged', substr(gzencode($a . $b . $end), 0, -12), 'tar.gz');
open('gz, sound', gzencode($a . $b . $end), 'tar.gz');
open('bz2, truncated', substr(bzcompress($a . $b . $end), 0, -12), 'tar.bz2');
open('no tar', str_repeat('hello ', 100));
open('no tar, another name', str_repeat('hello ', 100), 'dat');
open('short', 'hello');
open('empty', '');
open('zeros', $end);
open('a stub', $a . entry('.phar/stub.php', '<?php __HALT_COMPILER();') . $end);
open('a phar without a manifest', '<?php __HALT_COMPILER(); ?>', 'dat');

open('hard link', $a . entry('h', '', '1', 'a.txt') . $end);
open('hard link to nothing', $a . entry('h', '', '1', '/etc/hosts') . $end);
open('symlink', $a . entry('d/s', '', '2', 'b.txt') . $b . $end);
open('symlink to nothing', $a . entry('s', '', '2', '/etc/hosts') . $end);
open('long link', $a . entry('././@LongLink', 'target', 'K') . entry('s', '', '2', 'x') . $end);
open('long name, cut', $a . entry('././@LongLink', str_repeat('n', 120) . "\0", 'L'));
open('long name, empty', $a . entry('././@LongLink', '', 'L') . $end);
open('pax', entry('PaxHeader', '20 path=abc.txt12345', 'x') . $a . $end);
open('old headers', entry('a.txt', 'hello', '0', '', ['old' => 1])
    . entry('dd', '', "\0", '', ['old' => 1, 'mode' => '0040755']) . $end);
open('slash and no slash', $a . entry('e/', '') . entry('dir/', '', '5') . $end);
open('devices', $a . entry('fifo', '', '6') . entry('chr', '', '3') . $end);
open('twice', $a . entry('b', '1') . entry('a.txt', 'second') . $end);
open('alias', $a . entry('.phar/alias.txt', 'al') . $end);
open('bad alias', $a . entry('.phar/alias.txt', 'a/l') . $end);
open('long alias', $a . entry('.phar/alias.txt', str_repeat('a', 600)) . $end);

array_map('unlink', glob("$dir/*"));
rmdir($dir);
