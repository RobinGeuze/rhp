<?php

// fseek(), ftell() and fread() on directory handles: a plain directory goes
// back to its start whatever the offset, and phar:// counts entries.

$dir = sys_get_temp_dir() . '/rhp-dir-handle-seek-' . getmypid();
mkdir($dir);
touch("$dir/a");
touch("$dir/b");
$phar = new PharData("$dir/x.tar");
$phar['a'] = '1';
$phar['b'] = '2';
$phar['c/d'] = '3';
unset($phar);
$size = null;
foreach ([$dir, "glob://$dir/*", "phar://$dir/x.tar"] as $i => $u) {
    echo "== $i\n";
    $d = opendir($u);
    foreach ([[0, SEEK_END], [-1, SEEK_SET], [1, SEEK_SET], [0, SEEK_SET], [2, SEEK_SET], [1, SEEK_CUR], [-1, SEEK_CUR], [-1, SEEK_END], [99, SEEK_SET]] as [$o, $w]) {
        echo "$o/$w: ", fseek($d, $o, $w), ' ';
        $at = ftell($d);
        // (an entry is as long as the system's paths may be)
        $e = readdir($d);
        $size ??= ftell($d) - $at;
        echo intdiv($at, $size), '+', $at % $size, ' ', $i === 2 ? var_export($e, true) : gettype($e), ' ', json_encode(feof($d)), "\n";
    }
    rewinddir($d);
    echo gettype(readdir($d)), "\n";
    var_dump(@fread($d, 10), @fwrite($d, 'x'));
    closedir($d);
}
array_map('unlink', glob("$dir/*"));
rmdir($dir);
