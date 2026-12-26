<?php
// SimpleXML objects, fragments and entity references in trees that change
// document; a doctype that legacy DOM puts below an element.
$dtd = '<!DOCTYPE r [<!ENTITY e "ent">]><r><a k="1">t</a>&e;</r>';
$d = new DOMDocument;
$d->loadXML($dtd);
$e = new DOMDocument;
$e->loadXML('<q/>');
$a = $d->documentElement->firstChild;
$s = simplexml_import_dom($a);
$e->adoptNode($a);
$e->documentElement->appendChild($a);
unset($d, $a);
$s->addChild('new', 'v');
echo $s->asXML(), "\n", $e->saveXML();
var_dump(dom_import_simplexml($s)->ownerDocument === $e);

$m = fn() => Dom\XMLDocument::createFromString('<r xmlns:p="urn:p" xmlns="urn:d"><a p:q="2">t</a></r>');
[$d, $e] = [$m(), $m()];
$f = $d->createDocumentFragment();
$f->appendChild($d->documentElement->firstChild);
$n = $e->adoptNode($f);
echo $e->saveXml($n), "\n";
$a = $n->firstChild;
var_dump($a->namespaceURI, $a->attributes[0]->namespaceURI);
$x = $e->documentElement;
foreach ([$e->createElement('n'), $e->createDocumentFragment()] as $c) {
    var_dump($x->firstChild->replaceChild($c, $x->firstChild->firstChild)->nodeName);
    $x->firstChild->append('u');
}
echo $e->saveXml(), "\n";

$d = new DOMDocument;
$d->loadXML($dtd);
$t = $d->doctype->cloneNode(true);
$d->documentElement->append($t, 'str');
var_dump($t->parentNode->nodeName, $d->doctype === $t);
echo $d->saveXML();
$d->loadXML('<!DOCTYPE r [<!NOTATION n SYSTEM "n">]><r/>');
var_dump(@simplexml_import_dom($d->doctype->notations['n']));
echo error_get_last()['message'], "\n";
