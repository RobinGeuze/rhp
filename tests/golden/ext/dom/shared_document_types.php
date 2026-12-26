<?php
// A node of one DOM API read through the other: php's read handlers check
// no type.
$d = new DOMDocument;
$d->loadXML('<r a="1" xmlns:p="urn:p"><b><c/></b></r>');
$e = Dom\import_simplexml(simplexml_import_dom($d));
var_dump(get_class($e), get_class($e->ownerDocument), $e->ownerDocument === $d, get_class($e->parentNode));
$e->appendChild($e->ownerDocument->createElement('k'));
echo $d->saveXML();
$m = Dom\XMLDocument::createFromString('<r xmlns:p="urn:p"><a/></r>');
$x = new Dom\XPath($m);
$x->registerNamespace('php', 'http://php.net/xpath');
$x->registerPhpFunctionNS('urn:f', 'show', function ($nodes) {
    foreach ($nodes as $n) echo get_class($n), ' ', $n->nodeName, ' ', get_class($n->parentNode), ' ', get_class($n->ownerDocument), "\n";
    return 1;
});
$x->registerNamespace('f', 'urn:f');
var_dump($x->evaluate('f:show(//a/namespace::p)'));
// The getter of a user class is still checked.
class T { public ?DOMDocument $p { get => $this->q(); } function q(): mixed { return 5; } }
try { (new T)->p; } catch (TypeError $t) { echo $t->getMessage(), "\n"; }
