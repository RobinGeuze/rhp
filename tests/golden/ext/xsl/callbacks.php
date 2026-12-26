<?php
// What XSLTProcessor does with an exception pending, the arguments it checks
// itself, and what xsl:strip-space leaves of the source document.
ob_start(fn($s) => str_replace(__DIR__ . '/', '', $s));
const XSL = 'version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:php="http://php.net/xsl" xmlns:u="urn:u"';
function doc(string $x): DOMDocument { $d = new DOMDocument; $d->loadXML($x); return $d; }
function processor(string $body): XSLTProcessor { $p = new XSLTProcessor; $p->importStylesheet(doc('<xsl:stylesheet ' . XSL . ">$body</xsl:stylesheet>")); return $p; }
function attempt(callable $f): void {
    try { var_dump($f()); } catch (Throwable $e) {
        for (; $e; $e = $e->getPrevious()) { echo $e::class, ': ', $e->getMessage(), "\n"; }
    }
}
class Wrapper {
    public $context;
    function stream_open($p) { echo "open $p\n"; return true; }
    function stream_write($s) { echo "write\n"; return strlen($s); }
    function stream_close() { echo "close\n"; }
}
stream_wrapper_register('w', 'Wrapper');
$source = doc('<r><a>1</a><a>2</a></r>');
$each = fn(string $call) => '<xsl:template match="/"><o><xsl:for-each select="//a"><xsl:value-of select="' . $call . '"/></xsl:for-each></o></xsl:template>';

echo "-- a callback threw: where the result goes says nothing\n";
function fails() { static $n = 0; echo "called\n"; throw new Exception('e' . ++$n); }
$p = processor($each("php:function('fails', .)"));
$p->registerPHPFunctions();
foreach (['w://out', '/nonexistent/dir/out', 'http://127.0.0.1:1/', '/nonexistent/%00'] as $uri) { attempt(fn() => $p->transformToUri($source, $uri)); }
attempt(fn() => $p->transformToXml($source));

echo "-- each call of a function nobody registered\n";
$p = processor($each("php:function('nobody', .)"));
attempt(fn() => $p->transformToXml($source));
$p->registerPHPFunctions(['strrev']);
attempt(fn() => $p->transformToXml($source));
$p = processor($each("concat(php:function('fails', .), php:function('nobody', .))"));
$p->registerPHPFunctions(['fails', 'strrev']);
attempt(fn() => $p->transformToXml($source));
$x = new DOMXPath($source);
$x->registerNamespace('php', 'http://php.net/xpath');
$x->registerPHPFunctions(['strrev']);
attempt(fn() => $x->query("//a[php:function('nobody', .)]"));

echo "-- arguments\n";
class C { private function m() {} function __toString(): string { return 'c'; } }
foreach (['nosuch', ['X', 'y'], [], 5, [new C, 'm'], null] as $f) { attempt(fn() => (new XSLTProcessor)->registerPHPFunctionNS('urn:u', 'f', $f)); }
$p = new XSLTProcessor;
foreach ([null, 5, 1.5, true, new C, new stdClass, STDIN] as $name) { attempt(fn() => $p->setParameter('', $name, 'v')); }
foreach (['', '5', '1.5', '1', 'c'] as $name) { var_dump($p->getParameter('', $name)); }
attempt(fn() => $p->setParameter('', null));
attempt(fn() => $p->setParameter());
echo new ReflectionMethod($p, 'setParameter'), new ReflectionMethod($p, 'registerPHPFunctionNS');

echo "-- strip-space\n";
$s = doc("<r> <a> <b> </b>t </a> <c xml:space='preserve'> </c> </r>");
$children = $s->documentElement->childNodes;
var_dump($children->length);
$p = processor('<xsl:strip-space elements="r b"/><xsl:template match="/"><xsl:value-of select="count(//text())"/></xsl:template><xsl:output method="text"/>');
var_dump($p->transformToXml($s));
var_dump($children->length, $children->item(1)->nodeName);
echo $s->saveXML($s->documentElement), "\n";
