<?php
// The class name argument of simplexml_import_dom() and simplexml_load_string().
$d = new DOMDocument; $d->loadXML('<a b="1"/>');
class SS { function __toString() { return 'SimpleXMLElement'; } }
class MyS extends SimpleXMLElement {}
foreach ([5, null, 'nope', 'stdClass', new SS, 'MyS', [], 1.5, true, new stdClass] as $c) { try { var_dump(simplexml_import_dom($d, $c)); } catch (Throwable $e) { echo get_class($e), $e->getMessage(), "\n"; }
 try { var_dump(simplexml_load_string('<a/>', $c)); } catch (Throwable $e) { echo get_class($e), $e->getMessage(), "\n"; } }
class FF { function __toString() { return " \f"; } }
$s = simplexml_load_string('<a/>'); try { $s[new FF] = 1; } catch (Throwable $e) { echo get_class($e), $e->getMessage(), "\n"; } echo $s->asXML();
try { $s->{" \f"} = 1; } catch (Throwable $e) { echo get_class($e), $e->getMessage(), "\n"; } echo $s->asXML();
