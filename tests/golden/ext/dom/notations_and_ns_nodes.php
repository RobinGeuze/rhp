<?php
// Notations belong to their DTD, namespace nodes know their element while it lives
ob_start(fn ($out) => str_replace([__DIR__ . '/', dirname(__DIR__) . '/'], ['', 'ext/'], $out));
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
$xml = '<?xml version="1.0"?><!DOCTYPE r [<!ENTITY e "x"><!NOTATION GIF SYSTEM "v.exe"><!NOTATION PNG PUBLIC "pub" "p.exe"><!ENTITY im PUBLIC "-" "m.gif" NDATA GIF>]><r xmlns:a="urn:a" xmlns="urn:d"><a:b xmlns:c="urn:c"/></r>';
foreach (['DOM', 'Dom\\'] as $api) {
  $d = $api === 'DOM' ? new DOMDocument : null; if ($d) $d->loadXML($xml); else $d = Dom\XMLDocument::createFromString($xml);
  $t = $d->doctype; $n = $t->notations['GIF'];
  t(fn() => $n->parentNode === $t);
  t(fn() => $n->ownerDocument === $d);
  t(fn() => $n->isConnected);
  t(fn() => $n->parentElement);
  t(fn() => $n->getRootNode() === $d);
  t(fn() => $t->contains($n));
  t(fn() => get_class($n));
  t(fn() => count($t->notations));
  t(fn() => $t->notations->item(2));
  t(fn() => $t->notations->item(-1));
  t(fn() => $t->notations->item(PHP_INT_MAX));
  t(fn() => $t->notations[PHP_INT_MAX]);
  t(fn() => $t->entities->item(PHP_INT_MAX));
  t(fn() => $t->entities[-1]);
  t(fn() => $t->entities['zz']);
  t(fn() => isset($t->notations['PNG'], $t->entities['e']));
  t(function() use ($t) { $o = []; foreach ($t->notations as $k => $v) $o[] = "$k $v->nodeName $v->systemId"; sort($o); return $o; });
  t(fn() => $t->compareDocumentPosition($n) & 1);
  t(fn() => $t->notations["GIF"] === $t->notations["GIF"]);
  t(fn() => $d->documentElement->appendChild($n));
  t(fn() => $t->removeChild($n));
  t(fn() => $t->appendChild($n));
  t(fn() => get_class(clone $n));
  t(fn() => get_class($n->cloneNode()));
  t(fn() => get_class($d->importNode($n)));
  t(fn() => get_class($d->adoptNode($n)));
  t(fn() => $n->remove());
  t(fn() => $n->nodeValue = 'x');
  t(fn() => $n->textContent = 'x');
  t(fn() => $n->lookupNamespaceURI('a'));
  t(fn() => $n->getNodePath());
  t(fn() => $n->isEqualNode($t->notations['GIF']));
  t(fn() => $n->hasChildNodes());
  t(fn() => $n->normalize());
  t(fn() => $n->C14N());
  $e = $t->entities['im'];
  t(fn() => $e->parentNode === $t);
  t(fn() => $t->remove ?? null);
  t(fn() => $d->removeChild($t) === $t);
  t(fn() => [$n->isConnected, $e->isConnected, $n->parentNode === $t, $n->ownerDocument === $d]);
}
$d = new DOMDocument; $d->loadXML($xml);
$x = new DOMXPath($d);
foreach ($x->query('//namespace::*') as $ns) { t(fn() => [$ns->nodeName, $ns->nodeValue, $ns->isConnected, $ns->parentNode?->nodeName, $ns->parentElement?->nodeName, $ns->prefix, $ns->localName, $ns->namespaceURI, $d->documentElement->contains($ns), $ns->ownerDocument === $d]); }
$c = clone $ns; t(fn() => [$c->nodeName, $c->parentNode === $ns->parentNode, $c->isConnected]);
$b = $d->documentElement->firstChild; $ns = $b->getAttributeNode('xmlns:c'); t(fn() => $ns->parentNode === $b);
$d->documentElement->removeChild($b); t(fn() => [$ns->isConnected, $ns->parentNode === $b]);
unset($b); t(fn() => [$ns->isConnected, $ns->parentNode->nodeName]);
unset($c, $d, $x); t(fn() => [$ns->nodeName, $ns->nodeValue]);
