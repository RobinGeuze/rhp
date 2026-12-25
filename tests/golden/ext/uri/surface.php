<?php
// ext/uri as get_loaded_extensions(), phpinfo() and reflection show it.
// (Its place in the list depends on which extensions php loads as shared modules.)
var_dump(extension_loaded('uri'), in_array('uri', get_loaded_extensions(), true));
(new ReflectionExtension('uri'))->info();
var_dump((new ReflectionExtension('uri'))->getDependencies());
foreach ([Uri\Rfc3986\Uri::class, Uri\Rfc3986\UriBuilder::class, Uri\Rfc3986\UriType::class, Uri\Rfc3986\UriHostType::class,
    Uri\UriComparisonMode::class, Uri\UriException::class, Uri\UriError::class, Uri\InvalidUriException::class,
    Uri\WhatWg\Url::class, Uri\WhatWg\UrlBuilder::class, Uri\WhatWg\InvalidUrlException::class, Uri\WhatWg\UrlPercentEncodingMode::class, Uri\WhatWg\UrlHostType::class,
    Uri\WhatWg\UrlValidationError::class, Uri\WhatWg\UrlValidationErrorType::class] as $class) {
    $c = new ReflectionClass($class);
    echo implode(' ', Reflection::getModifierNames($c->getModifiers())), " $class : ", $c->getParentClass() ? $c->getParentClass()->name : '-',
        ' ', implode(',', $c->getInterfaceNames()), ' ', $c->getExtensionName(), ' ', var_export($c->isCloneable(), true), "\n";
    foreach ($c->getReflectionConstants() as $k) {
        echo "  case $k->name\n";
    }
    foreach ($c->getProperties() as $p) {
        if ($p->class === $class) {
            echo '  ', implode(' ', Reflection::getModifierNames($p->getModifiers())), ' ', $p->getType(), " \$$p->name\n";
        }
    }
    foreach ($c->getMethods() as $m) {
        if ($m->class !== $class) {
            continue;
        }
        echo '  ', implode(' ', Reflection::getModifierNames($m->getModifiers())), " $m->name(";
        foreach ($m->getParameters() as $p) {
            echo $p, count($p->getAttributes()) ? ' sensitive' : '', '; ';
        }
        echo '): ', $m->getReturnType() ?? $m->getTentativeReturnType(), "\n";
    }
}
