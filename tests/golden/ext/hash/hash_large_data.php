<?php
// The data is hashed where it is: no copy of it under the memory limit.
ini_set('memory_limit', '64M');
$data = str_repeat('a', 40000000);
foreach (['md5', 'sha256', 'sha3-256', 'tiger192,3', 'haval256,5', 'snefru'] as $algo) {
    echo $algo, ' ', hash($algo, $data), ' ', hash_hmac($algo, $data, 'k'), "\n";
}
