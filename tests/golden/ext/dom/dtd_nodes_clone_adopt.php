<?php
// Cloning, importing and adopting a document type and what it declares:
// what cannot be copied is an Invalid State Error in Dom\*, false in DOM*.
$src = '<!DOCTYPE r [<!NOTATION n SYSTEM "s"><!ENTITY e "x"><!ELEMENT r ANY>]><r k="v"/>';
$try = function (string $what, Closure $f) {
    try {
        $r = $f();
        echo "$what: ", is_object($r) ? get_class($r) : var_export($r, true), "\n";
    } catch (Throwable $e) {
        echo "$what: ", get_class($e), ': ', $e->getMessage(), "\n";
    }
};
$d = Dom\XMLDocument::createFromString($src);
foreach ([$d, $d->doctype, $d->doctype->entities['e'], $d->doctype->notations['n']] as $n) {
    echo '== ', get_class($n), "\n";
    $try('cloneNode', fn() => $n->cloneNode(true));
    $try('clone', fn() => clone $n);
    $try('adopt', fn() => $d->adoptNode($n));
    $try('import', fn() => Dom\XMLDocument::createEmpty()->importNode($n, true));
}
$o = new DOMDocument;
$o->loadXML($src);
foreach ([$o->doctype, $o->doctype->entities['e'], $o->doctype->notations['n']] as $n) {
    echo '== ', get_class($n), "\n";
    $try('cloneNode', fn() => $n->cloneNode(true));
    $try('adopt', fn() => $o->adoptNode($n));
}
