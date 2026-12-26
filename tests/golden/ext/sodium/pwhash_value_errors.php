<?php
// The argument errors of the password functions: ValueErrors in php 8.6,
// thrown with a trace that has no arguments. (Nothing here is hashed.)

function show(callable $f): void
{
    try {
        var_dump($f());
    } catch (Throwable $e) {
        echo $e::class, ': ', $e->getMessage(), ' ', json_encode($e->getTrace()[0]['args'] ?? null), "\n";
    }
}

$salt = str_repeat('s', SODIUM_CRYPTO_PWHASH_SALTBYTES);
$scryptSalt = str_repeat('s', SODIUM_CRYPTO_PWHASH_SCRYPTSALSA208SHA256_SALTBYTES);
$ops = SODIUM_CRYPTO_PWHASH_OPSLIMIT_INTERACTIVE;
$mem = SODIUM_CRYPTO_PWHASH_MEMLIMIT_INTERACTIVE;

foreach ([[0, $salt, $ops, $mem], [15, $salt, $ops, $mem], [32, 'short', $ops, $mem], [32, $salt, 0, $mem],
          [32, $salt, $ops, 0], [32, $salt, $ops, 8191], [0xffffffff, $salt, $ops, $mem], [32, $salt, 1, $mem, 1],
          [32, $salt, $ops, $mem, 99]] as $case) {
    [$len, $s, $o, $m] = $case;
    $algo = $case[4] ?? SODIUM_CRYPTO_PWHASH_ALG_DEFAULT;
    show(fn () => sodium_crypto_pwhash($len, 'secret', $s, $o, $m, $algo));
}
foreach ([[0, $mem], [$ops, 0], [$ops, 8191]] as [$o, $m]) {
    show(fn () => sodium_crypto_pwhash_str('secret', $o, $m));
}
foreach ([[0, $scryptSalt, $ops, $mem], [32, 'short', $ops, $mem], [32, $scryptSalt, 0, $mem], [32, $scryptSalt, $ops, 0]] as [$len, $s, $o, $m]) {
    show(fn () => sodium_crypto_pwhash_scryptsalsa208sha256($len, 'secret', $s, $o, $m));
}
foreach ([[0, $mem], [$ops, 0]] as [$o, $m]) {
    show(fn () => sodium_crypto_pwhash_scryptsalsa208sha256_str('secret', $o, $m));
}
show(fn () => sodium_memcmp('a', 'bc'));
