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
    fn() => chown($bad, []), fn() => chgrp($bad, []), fn() => lchown($bad, []), fn() => lchgrp($bad, []),
    fn() => simplexml_load_file($bad, []), fn() => simplexml_load_file($bad, 'x'),
    fn() => finfo_file(finfo_open(), $bad, []), fn() => finfo_file(finfo_open(), $bad, 0, 1),
    fn() => opendir($bad, 1), fn() => dir($bad, 1), fn() => finfo_buffer(finfo_open(), $bad, 0, 1),
    fn() => imagecreatefromgd2part($bad, []), fn() => imagecreatefromgd2part($bad, 0, 0, 1, []), fn() => putenv($bad),
    fn() => socket_addrinfo_lookup($bad, []), fn() => socket_addrinfo_lookup('a', $bad, 1), fn() => shell_exec($bad),
] as $f) {
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
