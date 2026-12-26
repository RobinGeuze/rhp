<?php
// Offsets of the node lists, class token arguments, XPath callback return values
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
chdir('/');
function t($f) { try { $r = $f(); var_dump($r); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
$d = Dom\HTMLDocument::createFromString('<p class="a b">x</p>', LIBXML_NOERROR); $p = $d->body->firstChild; $o = Dom\HTMLDocument::createEmpty();
t(fn() => $p->insertAdjacentElement(Dom\AdjacentPosition::AfterEnd, $o->createElement('q')));
t(fn() => $p->insertAdjacentElement(Dom\AdjacentPosition::BeforeBegin, $d->createElement('q'))->nodeName);
t(fn() => $p->insertAdjacentText(Dom\AdjacentPosition::AfterEnd, 'zz'));
$l = new DOMDocument; $l->loadXML('<r><a/></r>'); $a = $l->documentElement->firstChild;
t(fn() => $a->insertAdjacentElement('nope', new DOMElement('q'))); t(fn() => $a->insertAdjacentElement('BeforeBegin', new DOMElement('q'))->nodeName); t(fn() => $a->insertAdjacentText('nope', 'q')); t(fn() => $a->insertAdjacentText('afterEND', 'q'));
t(fn() => $l->documentElement->insertAdjacentElement('beforebegin', new DOMElement('z'))); 
$c = $p->classList;
foreach ([[1], [''], ['a b'], ["a\0"], [[]], [new stdClass]] as $x) { t(fn() => $c->add(...$x)); t(fn() => $c->remove(...$x)); t(fn() => $c->toggle(...$x)); t(fn() => $c->contains(...$x)); t(fn() => $c->replace($x[0], 'q')); t(fn() => $c[$x[0]]); t(fn() => isset($c[$x[0]])); }
t(fn() => $c->supports('x')); t(fn() => $c->item(PHP_INT_MAX)); t(fn() => $c->item(-1)); t(fn() => $c->item(0)); t(function() use ($c) { $c[0] = 'x'; }); t(function() use ($c) { unset($c[0]); }); t(function() use ($c) { $c[] = 1; });
foreach (['DOMNodeList', 'Dom\NodeList', 'Dom\HTMLCollection', 'Dom\NamedNodeMap'] as $k) { $v = match ($k) { 'DOMNodeList' => $l->documentElement->childNodes, 'Dom\NodeList' => $d->body->childNodes, 'Dom\HTMLCollection' => $d->getElementsByTagName('p'), default => $p->attributes };
 foreach ([PHP_INT_MAX, -1, 1.5, '0', 'x', [], null, true, new stdClass] as $i) { t(fn() => is_object($q = $v[$i]) ? $q->nodeName : $q); t(fn() => isset($v[$i])); t(fn() => is_object($q = $v->item($i)) ? $q->nodeName : $q); } t(function() use ($v) { $v[0] = 1; }); t(function() use ($v) { unset($v[0]); }); t(function() use ($v) { $v[] = 1; }); }
class An extends DOMElement {} $z = new class('x') extends DOMElement {};
t(fn() => preg_replace('~/.*~s', 'PATH', (string)get_class($z)));
foreach (['importNode' => fn() => (new DOMDocument)->importNode(new stdClass), 'x' => fn() => (new DOMXPath(new DOMDocument))->query('//a', $a)] as $f) t($f);
$xp = new DOMXPath($l); $xp->registerNamespace('php', 'http://php.net/xpath'); $xp->registerPhpFunctions();
foreach (['new stdClass', '[1]', 'new DOMDocument', '1.5', 'null', 'true', '"q"', 'new DOMAttr("q", "v")'] as $r) { eval("function f" . md5($r) . "() { return $r; }"); t(fn() => $xp->evaluate('string(php:function("f' . md5($r) . '", .))')); }
t(fn() => (new XMLWriter)->startDocument('1.0', "x\0"));
