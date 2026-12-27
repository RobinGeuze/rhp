<?php
// hash_file() and hash_hmac_file() read in chunks: a file may be larger than
// memory_limit. Every algorithm gives what it gives for the whole string.
$f = tempnam(sys_get_temp_dir(), 'rhp');
$h = fopen($f, 'w');
ftruncate($h, 30 << 20);
fclose($h);
ini_set('memory_limit', '16M');
foreach (['md5', 'crc32b', 'xxh3', 'xxh128', 'xxh64'] as $algo) {
    echo $algo, ' ', hash_file($algo, $f), "\n";
}
echo hash_hmac_file('sha1', $f, 'key'), "\n";
$data = implode(',', range(1, 30000));
file_put_contents($f, $data);
foreach (hash_algos() as $algo) {
    if (hash_file($algo, $f) !== hash($algo, $data)) {
        echo "$algo differs\n";
    }
}
foreach (hash_hmac_algos() as $algo) {
    foreach (['k', str_repeat('key', 99)] as $key) {
        if (hash_hmac_file($algo, $f, $key, true) !== hash_hmac($algo, $data, $key, true)) {
            echo "hmac $algo differs\n";
        }
    }
}
foreach (['xxh3', 'xxh128', 'xxh32', 'xxh64', 'murmur3a', 'murmur3c', 'murmur3f'] as $algo) {
    var_dump(hash_file($algo, $f, false, ['seed' => 42]) === hash($algo, $data, false, ['seed' => 42]));
}
$secret = ['secret' => str_repeat('s', 150)];
var_dump(hash_file('xxh3', $f, false, $secret) === hash('xxh3', $data, false, $secret));
unlink($f);
// the file is opened before the options are read
var_dump(@hash_file('xxh32', $f, false, ['seed' => 'x']));
foreach ([['xxh3', __FILE__, ['secret' => 'short']], ['md5', '', []]] as [$algo, $file, $options]) {
    try {
        hash_file($algo, $file, false, $options);
    } catch (Error $e) {
        echo get_class($e), ': ', $e->getMessage(), "\n";
    }
}
