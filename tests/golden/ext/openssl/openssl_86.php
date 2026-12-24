<?php
// openssl_sign()'s and openssl_verify()'s $salt_length, the null $aad,
// openssl_x509_parse()'s criticalExtensions and the php 8.6 texts.
set_error_handler(function ($no, $msg) {
    echo "[$no] $msg\n";
    return true;
});
$key = openssl_pkey_new(['private_key_bits' => 2048]);
$pub = openssl_pkey_get_details($key)['key'];
$PSS = OPENSSL_PKCS1_PSS_PADDING;
var_dump(OPENSSL_RSA_PSS_SALTLEN_DIGEST, OPENSSL_RSA_PSS_SALTLEN_AUTO, OPENSSL_RSA_PSS_SALTLEN_MAX);
foreach ([OPENSSL_RSA_PSS_SALTLEN_DIGEST, OPENSSL_RSA_PSS_SALTLEN_AUTO, OPENSSL_RSA_PSS_SALTLEN_MAX, 0, 20, 222, 223, -4] as $salt) {
    echo "salt $salt\n";
    if (!openssl_sign('data', $sig, $key, 'sha256', $PSS, $salt)) {
        while (openssl_error_string() !== false);
        continue;
    }
    foreach ([-1, -2, 0, 20, 32, 222] as $check) {
        echo " $check: ", openssl_verify('data', $sig, $pub, 'sha256', $PSS, $check);
    }
    echo "\n";
    while (openssl_error_string() !== false);
}
// (the padding is not PSS: the length is ignored)
var_dump(openssl_sign('data', $sig, $key, 'sha256', OPENSSL_PKCS1_PADDING, -99));
foreach (['openssl_sign', 'openssl_verify'] as $f) {
    try {
        $s = $sig;
        $f('data', $s, 'no key', 'sha256', $PSS, 1 << 40);
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
var_dump(openssl_sign('data', $s, 'no key', 'no digest'));

$tag = null;
$none = openssl_encrypt('text', 'aes-128-siv', str_repeat('k', 32), OPENSSL_RAW_DATA, '', $tag, null);
echo bin2hex($none . $tag), "\n";
$empty = openssl_encrypt('text', 'aes-128-siv', str_repeat('k', 32), OPENSSL_RAW_DATA, '', $tag2, '');
echo bin2hex($empty . $tag2), "\n";
var_dump(openssl_decrypt($none, 'aes-128-siv', str_repeat('k', 32), OPENSSL_RAW_DATA, '', $tag, null));
var_dump(openssl_decrypt($none, 'aes-128-siv', str_repeat('k', 32), OPENSSL_RAW_DATA, '', $tag, ''));
$a = openssl_encrypt('text', 'aes-128-gcm', str_repeat('k', 16), 0, str_repeat('i', 12), $tag, null);
$b = openssl_encrypt('text', 'aes-128-gcm', str_repeat('k', 16), 0, str_repeat('i', 12), $tag2);
var_dump($a === $b, $tag === $tag2);

$conf = tempnam(sys_get_temp_dir(), 'cnf');
file_put_contents($conf, "[req]\ndistinguished_name=dn\n[dn]\n[v3]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\nsubjectAltName=DNS:a.test\n[plain]\nsubjectAltName=DNS:a.test\n");
foreach (['v3', 'plain'] as $section) {
    $o = ['config' => $conf, 'x509_extensions' => $section, 'digest_alg' => 'sha256'];
    $x = openssl_csr_sign(openssl_csr_new(['commonName' => 'a'], $key, $o), null, $key, 1, $o);
    $p = openssl_x509_parse($x);
    echo implode(' ', array_keys($p)), "\n", json_encode($p['criticalExtensions'] ?? null), "\n";
}
unlink($conf);

class T { public int $sig = 1; }
$t = new T;
try {
    openssl_sign('data', $t->sig, $key);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}

// a name with a NUL byte is shown whole
$ec = ['private_key_type' => OPENSSL_KEYTYPE_EC];
foreach (["no\0pe", "prime\0"] as $curve) {
    var_dump(openssl_pkey_new($ec + ['curve_name' => $curve]));
    var_dump(openssl_pkey_new(['ec' => ['curve_name' => $curve]]));
}
$conf = tempnam(sys_get_temp_dir(), 'cnf');
file_put_contents($conf, "[req]\ndistinguished_name=dn\n[dn]\n");
$o = ['config' => $conf];
var_dump(openssl_csr_new(["no\0pe" => 'x', 'CN' => 'a'], $key, $o) instanceof OpenSSLCertificateSigningRequest);
var_dump(openssl_csr_new(['CN' => 'a'], $key, $o, ["bad\0x" => 'q']) instanceof OpenSSLCertificateSigningRequest);
unlink($conf);
