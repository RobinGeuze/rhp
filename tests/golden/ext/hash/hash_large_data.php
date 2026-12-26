<?php
// The data is hashed where it is: no copy of it under the memory limit.
ini_set('memory_limit', '5M');
$data = str_repeat('a', 2600000);
foreach (['sha256', 'tiger192,3'] as $algo) {
    echo $algo, ' ', hash($algo, $data), ' ', hash_hmac($algo, $data, 'k'), "\n";
}
