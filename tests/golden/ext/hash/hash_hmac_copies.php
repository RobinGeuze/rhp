<?php
// The copies of an HMAC context share its key: finishing or freeing one must
// leave the key of the others alone.
foreach (['short', str_repeat('long', 100)] as $key) {
    $want = [hash_hmac('sha256', 'ab', $key), hash_hmac('sha256', 'ac', $key), hash_hmac('sha256', 'a', $key)];
    $a = hash_init('sha256', HASH_HMAC, $key);
    hash_update($a, 'a');
    $b = hash_copy($a);
    $c = clone $a;
    $d = hash_copy($b);
    $e = clone $c;
    hash_update($a, 'b');
    var_dump(hash_final($a) === $want[0]);
    unset($a, $d);
    hash_update($b, 'c');
    var_dump(hash_final($b) === $want[1]);
    unset($b, $e);
    var_dump(hash_final($c) === $want[2]);
    try {
        hash_final($c);
    } catch (TypeError $t) {
        echo $t->getMessage(), "\n";
    }
    try {
        hash_copy($c);
    } catch (TypeError $t) {
        echo $t->getMessage(), "\n";
    }
    var_dump($c);
}
