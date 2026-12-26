<?php
// What goldens leave out because it depends on the libxml2 release: the text
// of a failed load (stdlib/file/data_url_readers, php_url_readers, the CLI
// fixture allow_url_fopen_off), the options Dom\XMLDocument allows
// (ext/dom/private_set_properties), and the count of xinclude() with a
// nested include and an entity's textContent (ext/dom/live_nodes).
set_error_handler(function ($n, $m) { echo "  [$n $m]\n"; return true; });
$d = new DOMDocument;
$r = new XMLReader;
foreach (['data:nocomma', 'php://nope', 'php://output', 'php://memory', 'nofile.xml', './no such file.xml'] as $u) {
    echo "$u\n";
    var_dump($d->load($u), simplexml_load_file($u), @$r->open($u));
    try { Dom\XMLDocument::createFromFile($u); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
try { Dom\XMLDocument::createFromString('<a/>', LIBXML_XINCLUDE); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }

$inc = tempnam(sys_get_temp_dir(), 'rhp_inc');
file_put_contents($inc, '<inc xmlns:z="urn:z"><z:a/>text</inc>');
$XI = 'xmlns:xi="http://www.w3.org/2001/XInclude"';
foreach ([
    "<r $XI><a><xi:include href='nope'><xi:fallback><b><xi:include href='$inc'><xi:fallback/></xi:include></b></xi:fallback></xi:include></a></r>",
    "<r $XI><xi:include href='$inc'/><xi:include href='$inc'/></r>",
    "<r $XI><xi:include href='nope'><xi:fallback/></xi:include></r>",
    "<r $XI><xi:include href='nope'/></r>",
] as $x) {
    $d = new DOMDocument;
    $d->loadXML($x);
    var_dump(@$d->xinclude());
}
unlink($inc);

$d = new DOMDocument;
$d->loadXML('<!DOCTYPE r [<!ENTITY e "ent<i/>x"><!ENTITY u SYSTEM "u.xml"><!ENTITY t "txt">]><r>a&e;b&t;</r>');
foreach (['e', 'u', 't'] as $n) {
    $e = $d->doctype->entities[$n];
    var_dump($e->nodeValue, $e->textContent, $e->childNodes->length);
}
