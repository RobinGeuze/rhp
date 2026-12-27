<?php
// fclose() of a popen() stream fails if the command did; pclose() has its
// exit code. Which extension the stream crypto status constants are of.
var_dump(fclose(popen('exit 0', 'r')), fclose(popen('exit 3', 'r')), pclose(popen('exit 3', 'r')));
$p = popen('exit 4', 'r');
$copy = $p;
var_dump(fclose($p), get_resource_type($copy));
try {
    pclose($copy);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
var_dump(fclose(fopen('php://memory', 'r')));
foreach (['STREAM_CRYPTO_STATUS_NONE', 'STREAM_CRYPTO_METHOD_ANY_CLIENT', 'OPENSSL_VERSION_TEXT'] as $c) {
    echo $c, ' ', (new ReflectionConstant($c))->getExtensionName(), "\n";
}
