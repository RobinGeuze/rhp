<?php
// What frameworks ask of the file system on every request: does a file
// exist, is it a file and how old is it (php answers the last two from one
// stat), and is a missing one missing.
function run(string $f, string $dir, int $n): int {
    $t = 0;
    for ($i = 0; $i < $n; $i++) {
        if (file_exists($f)) $t++;
        if (is_file($f) && filemtime($f) > 0) $t++;
        if (!file_exists($dir . '/missing.php')) $t++;
        if (is_dir($dir)) $t++;
    }
    return $t;
}
echo run(__FILE__, __DIR__, 130000), "\n";
