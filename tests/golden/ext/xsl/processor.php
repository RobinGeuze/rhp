<?php
// XSLTProcessor beyond php-src's tests: reuse, nesting, what lives on, errors.
const XSL = 'xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:php="http://php.net/xsl"';
function doc(string $xml): DOMDocument { $d = new DOMDocument; $d->loadXML($xml); return $d; }
function sheet(string $body, string $attrs = ''): DOMDocument {
    return doc('<xsl:stylesheet version="1.0" ' . XSL . " $attrs>$body</xsl:stylesheet>");
}
function attempt(callable $f): void {
    try { var_dump($f()); } catch (Throwable $e) { echo $e::class, ': ', $e->getMessage(), "\n"; }
}

echo "-- one processor, many sheets and documents\n";
$p = new XSLTProcessor;
for ($i = 0; $i < 200; $i++) {
    $p->importStylesheet(sheet('<xsl:output method="text"/><xsl:template match="/"><xsl:value-of select="concat(//b, ' . $i . ')"/></xsl:template>'));
    $out = $p->transformToXml(doc("<a><b>v$i-</b></a>"));
    if ($out !== "v$i-$i") { var_dump($out); }
}
echo $out, "\n";

echo "-- a transformation inside a callback of the same processor\n";
$depth = 0;
function nested($nodes) {
    global $p, $depth;
    if ($depth++ == 0) {
        $inner = $p->transformToXml(doc('<r><i>inner</i></r>'));
        return $nodes[0]->textContent . '+' . $inner . '+' . $nodes[0]->parentNode->nodeName;
    }
    return $nodes[0]->textContent;
}
$p->registerPHPFunctions('nested');
$p->importStylesheet(sheet('<xsl:output method="text"/><xsl:template match="/"><xsl:value-of select="php:function(\'nested\', //i)"/></xsl:template>'));
var_dump($p->transformToXml(doc('<r><i>outer</i></r>')));

echo "-- nodes a callback keeps outlive everything\n";
$kept = [];
$p = new XSLTProcessor;
$p->registerPHPFunctions(['keep' => function ($nodes) { global $kept; foreach ($nodes as $n) { $kept[] = $n; } return $nodes[0]; }]);
$p->importStylesheet(sheet('<xsl:variable name="tree"><t><u>temp</u></t></xsl:variable><xsl:key name="k" match="i" use="."/><xsl:template match="/"><o><xsl:copy-of select="php:function(\'keep\', //i)"/></o></xsl:template>'));
$source = doc('<r><i>one</i><i>two</i></r>');
echo $p->transformToXml($source);
unset($p, $source);
gc_collect_cycles();
foreach ($kept as $n) { echo $n->ownerDocument->saveXML($n), ' in ', $n->parentNode->nodeName, "\n"; }

echo "-- a callback changes the document it was given\n";
$p = new XSLTProcessor;
$p->registerPHPFunctions(['drop' => function ($nodes) { $nodes[0]->parentNode->removeChild($nodes[0]); return 'dropped'; }]);
$p->importStylesheet(sheet('<xsl:output method="text"/><xsl:template match="/"><xsl:value-of select="php:function(\'drop\', //i)"/>,<xsl:value-of select="count(//i)"/></xsl:template>'));
$source = doc('<r><i>one</i><i>two</i></r>');
echo $p->transformToXml($source), "\n", $source->saveXML();

echo "-- exceptions\n";
set_error_handler(function ($no, $msg) { echo "[$no] $msg\n"; return true; });
$p = new XSLTProcessor;
$p->registerPHPFunctions(['boom' => fn() => throw new LogicException('boom'), 'arr' => fn() => [1], 'obj' => fn() => new stdClass, 'null' => fn() => null, 'num' => fn() => 1.5]);
foreach (['boom', 'arr', 'obj', 'null', 'num', 'missing'] as $f) {
    $p->importStylesheet(sheet('<xsl:output method="text"/><xsl:template match="/">[<xsl:value-of select="php:function(\'' . $f . '\')"/>]</xsl:template>'));
    attempt(fn() => $p->transformToXml(doc('<r/>')));
    attempt(fn() => $p->transformToDoc(doc('<r/>'))->textContent);
}
attempt(fn() => (new XSLTProcessor)->transformToXml(doc('<r/>')));
attempt(fn() => clone $p);
attempt(fn() => serialize($p) !== '');
attempt(fn() => $p->importStylesheet(new stdClass));
attempt(fn() => $p->transformToXml(new DOMDocument));
attempt(fn() => $p->transformToDoc(doc('<r/>'), 'NoSuchClass'));
attempt(fn() => $p->transformToDoc(doc('<r/>'), 'stdClass'));
attempt(fn() => $p->maxTemplateDepth = 'abc');
attempt(fn() => $p->maxTemplateDepth = null);
$p->maxTemplateVars = '12';
attempt(fn() => $p->maxTemplateVars++);
attempt(fn() => $p->maxTemplateVars);
attempt(function () use ($p) { $p->maxTemplateVars[] = 1; });
attempt(fn() => $p->setParameter('urn:x', '{urn:y}a', '1'));
attempt(fn() => $p->setParameter('', ['a' => 'b', 5 => 'c']));
attempt(fn() => $p->getParameter('', 'a'));

echo "-- parameters are strings, whatever they hold\n";
$p = new XSLTProcessor;
$p->importStylesheet(sheet('<xsl:output method="text"/><xsl:param name="q"/><xsl:param name="n:q" xmlns:n="urn:n"/><xsl:template match="/"><xsl:value-of select="$q"/>|<xsl:value-of select="$n:q" xmlns:n="urn:n"/></xsl:template>'));
$p->setParameter('', 'q', '\'"//r');
$p->setParameter('urn:n', 'q', 'ns');
var_dump($p->transformToXml(doc('<r/>')));
var_dump($p->removeParameter('urn:n', 'q'), $p->removeParameter('urn:n', 'q'));
var_dump($p->transformToXml(doc('<r/>')));

echo "-- the sheet it was given stays as it was\n";
$s = sheet('<xsl:template match="/"><xsl:text> a </xsl:text>  <b/>  </xsl:template>');
$before = $s->saveXML();
$p->importStylesheet($s);
var_dump($before === $s->saveXML());
$s->documentElement->remove();
echo $p->transformToXml(doc('<r/>'));

echo "-- simplexml and the modern DOM\n";
$p->importStylesheet(simplexml_import_dom(sheet('<xsl:template match="/"><o><xsl:value-of select="name(/*)"/></o></xsl:template>')));
echo $p->transformToXml(simplexml_load_string('<sx/>'));
var_dump(get_class($p->transformToDoc(simplexml_load_string('<sx/>'))));
$r = $p->transformToDoc(Dom\XMLDocument::createFromString('<m/>'));
echo get_class($r), ' ', $r->saveXML();
$r = $p->transformToDoc(Dom\XMLDocument::createFromString('<m/>'), Dom\XMLDocument::class);
echo get_class($r), ' ', $r->saveXml(), "\n";

echo "-- limits\n";
$p = new XSLTProcessor;
$p->maxTemplateDepth = 5;
$p->importStylesheet(sheet('<xsl:template match="/"><xsl:call-template name="x"/></xsl:template><xsl:template name="x"><xsl:call-template name="x"/></xsl:template>'));
libxml_use_internal_errors(true);
var_dump($p->transformToXml(doc('<r/>')));
echo str_replace(getcwd(), "CWD", trim(libxml_get_errors()[0]->message)), "\n";
libxml_clear_errors();
libxml_use_internal_errors(false);

echo "-- reflection\n";
$c = new ReflectionClass('XSLTProcessor');
foreach ($c->getProperties() as $prop) { echo $prop; }
foreach ($c->getMethods() as $m) { echo $m; }
var_dump((new ReflectionExtension('xsl'))->getClassNames(), extension_loaded('XSL'));
var_dump(array_diff_key((new ReflectionExtension('xsl'))->getConstants(), ['LIBXSLT_VERSION' => 1, 'LIBXSLT_DOTTED_VERSION' => 1, 'LIBEXSLT_VERSION' => 1, 'LIBEXSLT_DOTTED_VERSION' => 1]));
