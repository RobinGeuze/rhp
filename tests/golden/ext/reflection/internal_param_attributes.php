<?php
// #[\SensitiveParameter] of internal functions' and methods' parameters.
function show(string $name, ReflectionFunctionAbstract $f): void {
    foreach ($f->getParameters() as $p) {
        foreach ($p->getAttributes() as $a) {
            echo "$name \$", $p->getName(), ' ', $a->getName(), ' ', json_encode($a->getArguments()), ' ', $a->getTarget(), "\n";
        }
    }
}
foreach (['crypt', 'password_hash', 'password_verify', 'hash_hmac', 'openssl_encrypt', 'openssl_private_decrypt', 'mysqli_connect', 'strlen'] as $f) {
    show($f, new ReflectionFunction($f));
}
foreach (['PDO' => ['__construct', 'connect'], 'SQLite3' => ['__construct', 'open'], 'ZipArchive' => ['setPassword', 'setEncryptionName'], 'PharData' => ['setSignatureAlgorithm'], 'mysqli' => ['real_connect']] as $c => $ms) {
    foreach ($ms as $m) { show("$c::$m", new ReflectionMethod($c, $m)); }
}
$p = (new ReflectionFunction('crypt'))->getParameters()[0];
echo $p, "\n", $p->getAttributes()[0];
var_dump($p->getAttributes()[0]->newInstance(), $p->getAttributes()[0]->isRepeated());
var_dump(count($p->getAttributes('SensitiveParameter')), count($p->getAttributes('Deprecated')), count($p->getAttributes(SensitiveParameter::class, ReflectionAttribute::IS_INSTANCEOF)));
echo strtok((string) new ReflectionExtension('core'), "\n"), "\n";
