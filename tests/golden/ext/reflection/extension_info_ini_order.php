<?php
// ReflectionExtension::info() lists an extension's directives in the order
// they were registered, until something sorts php's table for good.
function rows(string $ext): string {
    ob_start();
    (new ReflectionExtension($ext))->info();
    preg_match_all('/^(\S+) => .* => .*$/m', ob_get_clean(), $m);
    return implode(' ', $m[1]);
}
$exts = ['Core', 'exif', 'sqlite3', 'date', 'pcre', 'mbstring', 'mysqli', 'Phar', 'standard'];
foreach ($exts as $e) { echo "$e: ", rows($e), "\n"; }
ob_start();
(new ReflectionExtension('exif'))->info();
echo ob_get_clean();
echo "\nafter ini_get_all()\n";
ini_get_all('exif');
foreach ($exts as $e) { echo "$e: ", rows($e), "\n"; }
