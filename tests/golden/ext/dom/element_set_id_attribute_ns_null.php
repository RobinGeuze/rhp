<?php
// Dom\Element::setIdAttributeNS() takes null (and "" as null) for an
// attribute without a namespace; DOMElement's takes only the string.
$d = Dom\XMLDocument::createFromString('<r xmlns:p="urn:p"><a k="one"/><b k="two"/><c p:k="three"/></r>');
[$a, $b, $c] = iterator_to_array($d->documentElement->childNodes);
$a->setIdAttributeNS(null, 'k', true);
$b->setIdAttributeNS('', 'k', true);
$c->setIdAttributeNS('urn:p', 'k', true);
foreach (['one', 'two', 'three'] as $id) {
    var_dump($d->getElementById($id)?->nodeName);
}
$a->setIdAttributeNS(null, 'k', false);
var_dump($d->getElementById('one'));
try {
    $c->setIdAttributeNS(null, 'k', true);
} catch (DOMException $e) {
    echo $e->getMessage(), "\n";
}
$o = new DOMDocument;
$o->loadXML('<r k="one"/>');
try {
    $o->documentElement->setIdAttributeNS('', 'k', true);
} catch (DOMException $e) {
    echo $e->getMessage(), "\n";
}
