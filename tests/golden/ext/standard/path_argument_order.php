<?php
// Arguments are parsed in order: a NUL byte in the path comes before a wrong
// type after it.
$bad = "a\0b";
foreach ([
    fn() => chmod($bad, []), fn() => chmod([], $bad), fn() => touch($bad, []), fn() => mkdir($bad, []),
    fn() => file($bad, []), fn() => file_get_contents($bad, []), fn() => fopen($bad, []),
    fn() => file_put_contents($bad, 'x', []), fn() => scandir($bad, []), fn() => getimagesize($bad, []),
    fn() => copy($bad, []), fn() => copy('a', $bad), fn() => rename($bad, []), fn() => readfile($bad, []),
    fn() => md5_file($bad, []), fn() => parse_ini_file($bad, []), fn() => tempnam($bad, []), fn() => glob($bad, []),
] as $f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
