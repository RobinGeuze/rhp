<?php
// Which properties foreach finds on objects of the extensions, in and outside of a subclass.
error_reporting(E_ALL & ~E_DEPRECATED);
$d = new DOMDocument;
$d->loadXML('<!DOCTYPE r [<!ENTITY e "v"><!NOTATION n SYSTEM "n">]><r a="1">t<!--c--><?p i?></r>');
$h = Dom\HTMLDocument::createFromString('<!doctype html><p id="a">x</p>', LIBXML_NOERROR);
class Z extends ZipArchive { public $mine = 1; function all() { foreach ($this as $k => $v) echo $k, '=', json_encode($v), ' '; echo "\n"; } }
class T extends DOMDocumentType { public $mine = 1; }
class E extends DOMElement { public $mine = 1; }
class X extends XMLReader { public $mine = 1; }
$z = new Z; $z->all();
$objects = [$d, $d->doctype, $d->doctype->entities->item(0), $d->documentElement, $d->documentElement->attributes->item(0),
    $d->documentElement->firstChild, $d->documentElement->childNodes->item(1), $d->documentElement->childNodes->item(2), $d->createDocumentFragment(),
    $d->implementation, new DOMXPath($d), new T, new E('e'), $h, $h->doctype, $h->body, $h->body->firstChild->attributes->item(0), $h->implementation,
    new Dom\XPath($h), new ZipArchive, $z, new XMLReader, new X, new DateInterval('P1D'), simplexml_load_string('<r><a/></r>'),
    new Exception('m'), new SplObjectStorage, new SplFixedArray(1), hash_init('md5'), new XMLWriter, new Collator('en'), new SplMaxHeap];
foreach ($objects as $o) {
    echo get_class($o), ':';
    foreach ($o as $k => $v) echo ' ', is_object($k) ? '?' : $k;
    echo ' |';
    foreach ((array) $o as $k => $v) echo ' ', str_replace("\0", '~', $k);
    echo ' |';
    foreach (get_object_vars($o) as $k => $v) echo ' ', $k;
    echo "\n";
}
