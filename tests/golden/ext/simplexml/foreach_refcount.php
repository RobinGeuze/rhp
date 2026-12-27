<?php
// foreach over a SimpleXMLElement.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
// SimpleXMLElement's iterator holds the current element itself.
$simple = new SimpleXMLElement('<root><a/><b/></root>');
foreach ($simple as $x) { debug_zval_dump($x); }
class I implements IteratorAggregate { function getIterator(): Iterator { return new SimpleXMLElement('<r><c/></r>'); } }
foreach (new I as $x) { debug_zval_dump($x); }
