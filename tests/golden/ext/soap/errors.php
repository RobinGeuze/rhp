<?php
// Arguments and options ext/soap refuses, and what its classes look like.
error_reporting(E_ALL);
function local() {}
foreach (['SoapClient', 'SoapServer', 'SoapFault', 'SoapVar', 'Soap\Url', 'Soap\Sdl'] as $c) {
    $r = new ReflectionClass($c);
    echo $c, ' ', json_encode([$r->isCloneable(), $r->isInstantiable(), $r->isFinal(), $r->isInternal()]), ' ', implode(' ', get_class_methods($c)), "\n";
}
$c = new SoapClient(null, ['uri' => 'u', 'location' => 'l', 'login' => 'a', 'password' => 'b', 'user_agent' => 'ua', 'classmap' => ['a' => 'b']]);
$s = new SoapServer(null, ['uri' => 'u']);
$f = new SoapFault(['ns', 'c'], 'msg', 'act', ['d' => 1], 'nm', 'hf', 'de');
$tries = [
    'url' => fn() => new Soap\Url,
    'sdl' => fn() => new Soap\Sdl,
    'clone' => fn() => clone $c,
    'header' => [fn() => new SoapHeader('', 'n'), fn() => new SoapHeader('a', ''), fn() => new SoapHeader('a', 'n', 1, false, 'ab'), fn() => new SoapHeader('a', 'n', 1, false, 9)],
    'param' => fn() => new SoapParam(1, ''),
    'var' => fn() => new SoapVar(1, 5555),
    'fault' => [fn() => new SoapFault('', 'x'), fn() => new SoapFault(['a'], 'x'), fn() => new SoapFault(['a', 1], 'x')],
    'server' => [
        fn() => new SoapServer(null), fn() => new SoapServer(null, ['uri' => 1]),
        fn() => new SoapServer(null, ['uri' => 'a', 'soap_version' => 7]), fn() => new SoapServer(null, ['uri' => 'a', 'encoding' => 'nope']),
        fn() => new SoapServer(null, ['uri' => 'a', 'classmap' => [1]]), fn() => new SoapServer(null, ['uri' => 'a', 'typemap' => 1]),
        fn() => new SoapServer(null, ['uri' => 'a', 'features' => 'x']),
    ],
    'methods' => [
        fn() => $s->setClass('nope'), fn() => $s->addFunction('nope'), fn() => $s->addFunction([1]), fn() => $s->addFunction(3), fn() => $s->addFunction(1.5),
        fn() => $s->addFunction(['local', 'strlen']), fn() => $s->getFunctions(), fn() => $s->setPersistence(1), fn() => $s->setObject($f), fn() => $s->addSoapHeader(new SoapHeader('a', 'b')),
    ],
    'client' => [
        fn() => new SoapClient(null), fn() => new SoapClient(null, ['uri' => 'x']), fn() => new SoapClient(null, ['typemap' => [1], 'uri' => '', 'location' => '']),
        fn() => $c->__setSoapHeaders(5), fn() => $c->__soapCall('a', [], null, 5), fn() => $c->foo(),
        fn() => $c->__setLocation('q'), fn() => $c->__setLocation(), fn() => $c->__setCookie('a', 'b'), fn() => $c->__getCookies(), fn() => $c->__getFunctions(), fn() => $c->__getLastRequest(),
    ],
    'is fault' => [fn() => is_soap_fault($f), fn() => is_soap_fault(1), fn() => use_soap_error_handler(false), fn() => use_soap_error_handler()],
];
foreach ($tries as $what => $list) {
    foreach (is_array($list) ? $list : [$list] as $t) {
        echo "$what: ";
        try { var_dump($t()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
    }
}
unset($f->xdebug_message);
var_dump($f->faultcode, $f->faultcodens, $f->faultstring, $f->faultactor, $f->detail, $f->_name, $f->headerfault, $f->lang);

// an object whose constructor never ran
$raw = (new ReflectionClass('SoapClient'))->newInstanceWithoutConstructor();
foreach ([fn() => $raw->f(), fn() => $raw->__getTypes(), fn() => $raw->__getLastResponse()] as $t) {
    try { var_dump($t()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
