<?php
// DOM's read-only properties are private(set); its lists have dimension handlers
ob_start(fn ($out) => str_replace([__DIR__ . '/', dirname(__DIR__) . '/'], ['', 'ext/'], $out));
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
class El extends DOMElement { public $mine = 1; function w() { $this->tagName = 'x'; } static function s($e) { $e->tagName = 'y'; }
  function inc() { $this->nodeType++; } function r() { $x = &$this->nodeType; $x = 5; return $this->nodeType; } }
class Other { static function s($e) { $e->tagName = 'y'; } static function u($e) { unset($e->tagName); } }
$d = new DOMDocument; $d->loadXML('<r a="1"><b/>t</r>');
$d->registerNodeClass('DOMElement', 'El');
$d2 = new DOMDocument; $d2->registerNodeClass('DOMElement', 'El'); $d2->loadXML('<r a="1"><b/>t</r>'); $r = $d2->documentElement;
t(fn() => $r->tagName = 1);
t(fn() => $r->w());
t(fn() => El::s($r));
t(fn() => Other::s($r));
t(fn() => Other::u($r));
t(fn() => $r->inc());
t(fn() => $r->r());
t(function() use ($r) { $x = &$r->nodeName; $x = 'zz'; return $r->nodeName; });
t(function() use ($r) { $r->childNodes[0] = 1; });
t(function() use ($r) { $r->childNodes[] = 1; });
t(function() use ($r) { unset($r->childNodes[0]); });
t(function() use ($r) { $r->firstChild->foo = 1; return $r->firstChild->foo ?? null; });
t(function() use ($r) { $r->attributes['a']->value .= 'x'; return $r->getAttribute('a'); });
t(function() use ($r) { $r->nodeType .= 'x'; });
t(function() use ($r) { $r->nodeType ??= 'x'; return $r->nodeType; });
t(function() use ($r) { $r->nextSibling ??= 'x'; });
t(function() use ($r) { [$r->nodeType] = [1]; });
t(function() use ($r) { foreach ([1] as $r->nodeType); });
t(function() use ($r) { foreach ($r->childNodes as &$x); });
t(function() use ($r) { return isset($r->childNodes[0], $r->childNodes['a']) ; });
t(function() use ($r) { return [empty($r->childNodes[0]), empty($r->childNodes[9]), $r->childNodes[9] ?? 'def', $r->childNodes['1x']->nodeValue ?? 7, $r->childNodes[null]->nodeName, $r->childNodes[1.7]->nodeName]; });
t(function() use ($r) { return [isset($r->attributes['a']), isset($r->attributes['b']), $r->attributes['b'], $r->attributes['b'] ?? 5, isset($r->attributes[0]), isset($r->attributes[-1])]; });
t(function() use ($r) { return $r->attributes[-1]; });
t(function() use ($r) { return $r->attributes[-1] ?? 3; });
t(function() use ($r) { return $r->attributes[PHP_INT_MAX]; });
t(function() use ($r) { return $r->attributes->item(PHP_INT_MAX); });
t(function() use ($r) { $r->attributes[][] = 1; });
t(function() use ($r) { $r->attributes['a'] = 1; });
t(function() use ($r) { return $r->childNodes instanceof ArrayAccess; });
t(function() use ($r) { return $r->childNodes->offsetGet(0); });
t(fn() => clone($r, ['tagName' => 'q']));
t(fn() => (new ReflectionProperty('DOMElement', 'tagName'))->setValue($r, 'x'));
t(fn() => (string)new ReflectionProperty('DOMElement', 'tagName'));
t(fn() => (new ReflectionProperty('DOMElement', 'tagName'))->isWritable(null, $r));
t(fn() => (new ReflectionProperty('DOMElement', 'tagName'))->getModifiers());
t(function() { $d = new DOMDocument; $d->xmlEncoding = null; });
t(function() { $d = Dom\HTMLDocument::createEmpty(); $d->childNodes = 1; });
t(function() { $d = Dom\HTMLDocument::createEmpty(); $d->doctype = 1; });
t(function() { $d = Dom\HTMLDocument::createEmpty(); unset($d->doctype); });
t(function() { $d = Dom\HTMLDocument::createEmpty(); $d->implementation = 1; });
t(function() { $d = Dom\HTMLDocument::createFromString('<p class=a>', LIBXML_NOERROR); $p=$d->body->firstChild; $p->classList = 1; });
t(function() { $d = Dom\HTMLDocument::createFromString('<p class=a>', LIBXML_NOERROR); $p=$d->body->firstChild; $p->classList->value = 'b'; $p->classList[0] = 'q'; });
t(function() { $d = Dom\HTMLDocument::createFromString('<p class=a>', LIBXML_NOERROR); $p=$d->body->firstChild; unset($p->classList); });
t(function() { $d = Dom\HTMLDocument::createFromString('<p class=a>', LIBXML_NOERROR); $p=$d->body->firstChild; $p->children = 1; });
t(function() { $x = new DOMXPath(new DOMDocument); $x->document = 1; });
t(function() { $a = new class('x') extends DOMElement {}; unset($a->tagName); });
t(fn() => Dom\XMLDocument::createFromString('<a/>', LIBXML_XINCLUDE));
t(fn() => property_exists('DOMElement','tagName') && property_exists('XMLReader','nodeType'));
class Bad extends DOMText { function __set($n, $v) { echo "set $n\n"; } }
t(function() { $b = new Bad('x'); $b->length = 3; });
t(function() { $b = new Bad('x'); $b->zork = 3; });
