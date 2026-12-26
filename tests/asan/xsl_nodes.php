<?php
// XSLTProcessor and the libxml2 trees it shares with DOM and SimpleXML: nodes
// a callback keeps, moves or frees, results and sheets that outlive the
// processor, nested transformations and ones an exception ends. The output
// does not matter here (tests/golden/ext/xsl compares it).
ob_start();
set_error_handler(fn() => true);
const XSL = 'version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform" xmlns:php="http://php.net/xsl" xmlns:q="urn:q"';
function doc(string $x): DOMDocument { $d = new DOMDocument; $d->loadXML($x); return $d; }
function sheet(string $body): DOMDocument { return doc('<xsl:stylesheet ' . XSL . ">$body</xsl:stylesheet>"); }
$kept = [];
$modes = [
    'keep' => function ($n) use (&$kept) { array_push($kept, ...$n); return $n; },
    'remove' => function ($n) use (&$kept) { foreach ($n as $x) { $x->parentNode?->removeChild($x); $kept[] = $x; } return $n[0] ?? null; },
    'free' => function ($n) { foreach ($n as $x) { $x->parentNode?->removeChild($x); } unset($x, $n); return 'gone'; },
    'new' => function ($n) use (&$kept) { $d = doc('<z xmlns="urn:z" a="b"><y/></z>'); return $kept[] = $d->documentElement; },
    'list' => fn($n) => doc('<z><y/><y>2</y></z>')->getElementsByTagName('y'),
    'ns' => fn($n) => (new DOMXPath($n[0]->ownerDocument))->query('//namespace::*'),
    'nested' => function ($n) use (&$p, &$kept) {
        static $in = false;
        if ($in) { array_push($kept, ...$n); return 'in'; }
        $in = true;
        try { $kept[] = $r = $p->transformToDoc(doc('<r xmlns:q="urn:q"><i>x<j q:k="1"/></i></r>')); } finally { $in = false; }
        return $r;
    },
    'throw' => function ($n) use (&$kept) { array_push($kept, ...$n); throw new Exception('x'); },
    'import' => function ($n) use (&$p) { try { $p->importStylesheet(doc('<a/>')); } catch (Error) {} return $n[0]; },
];
$bodies = [
    '<xsl:template match="/"><o><xsl:copy-of select="php:function(\'%s\', //i | //i/@* | //i/text())"/><xsl:value-of select="count(//*)"/></o></xsl:template>',
    '<xsl:key name="k" match="i" use="."/><xsl:template match="/"><o><xsl:value-of select="php:function(\'%s\', key(\'k\', \'x\') | //i)"/><xsl:value-of select="php:functionString(\'strrev\', //i)"/></o></xsl:template>',
    '<xsl:variable name="v"><t q:w="1"><u>temp</u></t></xsl:variable><xsl:template match="/"><o><xsl:for-each select="//*"><xsl:copy-of select="php:function(\'%s\', $v | //namespace::*)"/></xsl:for-each></o></xsl:template>',
];
foreach ([false, true] as $clone) foreach ($modes as $name => $f) foreach ($bodies as $b) foreach (['dom', 'sxe', 'modern'] as $kind) {
    $p = new XSLTProcessor;
    $p->cloneDocument = $clone;
    $p->registerPHPFunctions([$name => $f, 'strrev']);
    $s = sheet(sprintf($b, $name));
    $p->importStylesheet($s);
    $xml = '<r xmlns:q="urn:q"><i>x<j q:k="1"/></i><i a="1">y</i></r>';
    $d = match ($kind) { 'dom' => doc($xml), 'sxe' => simplexml_load_string($xml), 'modern' => Dom\XMLDocument::createFromString($xml) };
    foreach (['transformToXml', 'transformToDoc'] as $m) try { $kept[] = $p->$m($d); } catch (Throwable $e) { $kept[] = $e; }
    $s->documentElement->remove();
    unset($s, $d);
    if (mt_rand(0, 1)) { unset($p); }
    foreach ($kept as $k) if ($k instanceof DOMNode || $k instanceof Dom\Node) { echo $k->nodeName, $k->textContent, $k->parentNode?->nodeName, $k->ownerDocument?->documentElement?->nodeName; }
    if (count($kept) > 40) { shuffle($kept); $kept = array_slice($kept, 20); }
}
$p = new XSLTProcessor;
foreach (['<a/>', '<xsl:stylesheet ' . XSL . '><xsl:template match="["/></xsl:stylesheet>', '<xsl:stylesheet ' . XSL . '><xsl:include href="none"/></xsl:stylesheet>'] as $bad) { $p->importStylesheet(doc($bad)); try { $p->transformToXml(doc('<r/>')); } catch (Error) {} }
// xsl:strip-space takes blank text nodes out of the source document: those
// that objects hold stay with them.
foreach ([false, true] as $clone) foreach (['dom', 'modern'] as $kind) {
    $xml = "<r> <i>\n<j> </j> x </i> <k xml:space='preserve'> </k> </r>";
    $d = $kind === 'dom' ? doc($xml) : Dom\XMLDocument::createFromString($xml);
    $x = $kind === 'dom' ? new DOMXPath($d) : new Dom\XPath($d);
    $held = iterator_to_array($x->query('//text()'), false);
    $children = $d->documentElement->childNodes;
    $second = $children->item(2);
    $first = $children->item(0);
    $p = new XSLTProcessor;
    $p->cloneDocument = $clone;
    $p->registerPHPFunctions($modes);
    $p->importStylesheet(sheet('<xsl:strip-space elements="r j"/><xsl:template match="/"><o><xsl:value-of select="php:function(\'keep\', //text())"/></o></xsl:template>'));
    $p->transformToXml($d);
    $p->transformToDoc($d);
    foreach ([...$held, ...$kept, ...$children, $children->item(1), $children->item(2), $second, $first] as $n) { if ($n) { echo $n->nodeValue, $n->parentNode?->nodeName, $n->nextSibling?->nodeName; } }
    $d->documentElement->appendChild($first);
    unset($d, $x, $children, $p);
    foreach ([...$held, ...$kept] as $n) { echo $n->nodeValue, $n->ownerDocument?->nodeName; }
}
$kept = [];
gc_collect_cycles();
ob_end_clean();
echo "ok\n";
