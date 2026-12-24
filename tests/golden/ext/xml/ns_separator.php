<?php
// xml_parser_create_ns() uses the whole separator
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
t(fn() => serialize(xml_parser_create()));
foreach (['::', '', "a\0b", ':', 'xyz'] as $sep) { $p = xml_parser_create_ns('UTF-8', $sep); xml_parser_set_option($p, XML_OPTION_CASE_FOLDING, 0); xml_set_element_handler($p, function($p, $n, $a) { var_dump($n, $a); }, function($p, $n) { var_dump($n); });
 t(fn() => xml_parse($p, '<a xmlns="urn:x" xmlns:q="urn:q" q:z="1" y="2"><q:b/></a>', true)); }
