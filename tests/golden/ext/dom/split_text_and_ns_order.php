<?php
// splitText() keeps its text as it is; the order of namespace declarations
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
t(function() { $d = new DOMDocument; $d->loadXML('<a>x&amp;yé&lt;z</a>'); $t = $d->documentElement->firstChild; $n = $t->splitText(3); return [$t->data, $n->data, $d->saveXML()]; });
t(function() { $t = new DOMText('a&amp;b'); $n = $t->splitText(2); return [$t->data, $n->data]; });
t(function() { $d = new DOMDocument; $c = $d->createCDATASection('ab&c'); $n = $c->splitText(1); return [$c->data, $n->data, get_class($n)]; });
$src = '<r z="0" xmlns:b="urn:b" y="1" xmlns="urn:d" xmlns:a="urn:a" a:k="v"><a:c xmlns:e="urn:e" q="1"/></r>';
t(function() use ($src) { $d = Dom\XMLDocument::createFromString($src); foreach ($d->documentElement->attributes as $k => $a) echo $k, '=', $a->value, ' ', $a->previousSibling?->nodeName, ' ', $a->nextSibling?->nodeName, "\n"; return $d->saveXml(); });
