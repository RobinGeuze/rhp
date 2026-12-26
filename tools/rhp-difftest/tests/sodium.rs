//! What ext/sodium has only with a recent libsodium: IPCRYPT, sodium_ip2bin
//! and the XOFs (1.0.21), the KEMs (1.0.22). A golden cannot hold them, as
//! the functions, constants and classes are missing with an older library;
//! rhp must have what the php on the same machine has. Skips without `php`.

use rhp_difftest::{diff_source, php_available};

const SRC: &str = r#"<?php
function t(callable $f): void {
    try { var_dump($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; }
}
$new = '/xof|ipcrypt|kem|ip2bin|bin2ip/i';
print_r(preg_grep($new, get_extension_funcs('sodium')));
print_r(array_filter(get_defined_constants(true)['sodium'], fn ($k) => preg_match($new, $k), ARRAY_FILTER_USE_KEY));
print_r((new ReflectionExtension('sodium'))->getClassNames());

foreach (['shake128', 'shake256', 'turboshake128', 'turboshake256'] as $v) {
    $f = "sodium_crypto_xof_$v";
    if (!function_exists($f)) continue;
    echo "== $v\n";
    t(fn () => bin2hex($f(5, 'abc')) . bin2hex($f(300, '')));
    t(fn () => $f(0, 'abc'));
    $s = "{$f}_init"();
    "{$f}_update"($s, 'ab');
    "{$f}_update"($s, 'c');
    t(fn () => bin2hex("{$f}_squeeze"($s, 3)) . bin2hex("{$f}_squeeze"($s, 2)));
    t(fn () => "{$f}_update"($s, 'x'));
    t(fn () => "{$f}_squeeze"($s, 0));
    t(fn () => new ($s::class));
    t(fn () => serialize($s));
    $s = "{$f}_init"();
    "{$f}_update"($s, 'common');
    $copy = clone $s;
    "{$f}_update"($s, ' a');
    "{$f}_update"($copy, ' b');
    t(fn () => bin2hex("{$f}_squeeze"($s, 8)) . bin2hex("{$f}_squeeze"($copy, 8)));
    t(fn () => (new ReflectionClass($s))->newInstanceWithoutConstructor());
    foreach ([0, 1, 127, 128] as $domain) {
        t(fn () => bin2hex("{$f}_squeeze"("{$f}_init"($domain), 8)));
    }
}
foreach (['', 'nd_', 'ndx_', 'pfx_'] as $v) {
    $f = "sodium_crypto_ipcrypt_$v";
    if (!function_exists("{$f}encrypt")) continue;
    echo "== ipcrypt $v\n";
    $n = strlen("{$f}keygen"());
    $key = str_repeat("\1\2", intdiv($n, 2));
    foreach (['1.2.3.4', '::1', '', '1.2.3', "1.2.3.4\0"] as $ip) {
        t(function () use ($f, $v, $ip, $key) {
            $e = "{$f}encrypt"($ip, $key);
            // The nd forms draw a random tweak.
            echo str_starts_with($v, 'nd') ? strlen($e) : $e, "\n";
            return "{$f}decrypt"($e, $key);
        });
    }
    t(fn () => "{$f}encrypt"('1.2.3.4', 'short'));
    t(fn () => "{$f}decrypt"('zz', $key));
    t(fn () => "{$f}decrypt"('zz', 'short'));
}
if (function_exists('sodium_ip2bin')) {
    foreach (['1.2.3.4', '::1', 'x', ''] as $ip) t(fn () => bin2hex(sodium_ip2bin($ip)));
    foreach (['', str_repeat("\0", 16), str_repeat("\1", 16)] as $bin) t(fn () => sodium_bin2ip($bin));
}
foreach (['', 'mlkem768_'] as $v) {
    $f = "sodium_crypto_kem_$v";
    if (!function_exists("{$f}enc")) continue;
    echo "== kem $v\n";
    $pair = "{$f}seed_keypair"(str_repeat('s', constant(strtoupper("{$f}SEEDBYTES"))));
    $secret = "{$f}secretkey"($pair);
    $public = "{$f}publickey"($pair);
    echo md5($pair), md5($secret), md5($public), "\n";
    [$ct, $shared] = "{$f}enc"($public);
    var_dump(strlen($ct), strlen($shared), "{$f}dec"($ct, $secret) === $shared);
    echo md5("{$f}dec"(str_repeat('c', strlen($ct)), $secret)), "\n";
    foreach (['seed_keypair', 'secretkey', 'publickey', 'enc'] as $n) t(fn () => "$f$n"(''));
    t(fn () => "{$f}dec"('', $secret));
    t(fn () => "{$f}dec"($ct, ''));
}
"#;

#[test]
fn new_libsodium_functions_match_php() {
    if !php_available() {
        eprintln!("[sodium] no php — skipping");
        return;
    }
    if let Some(why) = diff_source(SRC.as_bytes()).failure() {
        panic!("[sodium] {why}");
    }
}
