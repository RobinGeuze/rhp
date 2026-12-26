<?php
// Constants keep the name they were registered with, whatever the spelling
// asked for, and belong to the module that registers them.
foreach (['dom\INDEX_SIZE_ERR', '\DOM\HTML_NO_DEFAULT_NS', 'STREAM_CRYPTO_STATUS_WANT_READ'] as $name) {
    $c = new ReflectionConstant($name);
    var_dump($c->name, $c->getName(), $c->getNamespaceName(), $c->getExtensionName());
    echo $c;
}
var_dump(isset((new ReflectionExtension('dom'))->getConstants()['Dom\SYNTAX_ERR']));
var_dump(isset((new ReflectionExtension('standard'))->getConstants()['STREAM_CRYPTO_STATUS_NONE']));
var_dump(isset((new ReflectionExtension('openssl'))->getConstants()['STREAM_CRYPTO_STATUS_NONE']));
var_dump((new ReflectionExtension('sodium'))->getDependencies());
