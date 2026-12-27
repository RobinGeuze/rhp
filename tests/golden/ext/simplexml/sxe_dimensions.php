<?php
// SimpleXMLElement's dimension handlers (php 8.6: it is no ArrayAccess)
ob_start(fn ($out) => str_replace([__DIR__ . '/', dirname(__DIR__) . '/'], ['', 'ext/'], $out));
set_error_handler(function ($no, $msg) { echo "[$no] ", preg_replace("~\{closure:.*?:(\d+)\}~", "{closure}", $msg), "
"; return true; });
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
class SA extends SimpleXMLElement implements ArrayAccess { 
  function offsetGet($o): mixed { echo "og\n"; return 1; } function offsetSet($o, $v): void { echo "os\n"; } function offsetExists($o): bool { echo "oe\n"; return true; } function offsetUnset($o): void { echo "ou\n"; } }
$x = '<r a="1" b=""><c>one</c><c n="2">two</c><d/></r>';
foreach (['SimpleXMLElement', 'SA'] as $c) {
 $s = new $c($x);
 t(fn() => (string)$s['a']); t(fn() => isset($s['a'])); t(fn() => empty($s['b'])); t(fn() => isset($s['zz'])); t(fn() => $s['zz']); t(fn() => $s['zz'] ?? 'dd');
 t(function() use ($s) { $s['a'] = 5; $s['q'] = 'w'; $s['a'] .= 'z'; $s['n'] = 1; $s['n'] += 4; return $s->asXML(); });
 t(function() use ($s) { $s['n']++; return $s->asXML(); });
 t(function() use ($s) { $s['new'] ??= 'nv'; $s['a'] ??= 'nv'; return $s->asXML(); });
 t(function() use ($s) { unset($s['a'], $s['zz']); return $s->asXML(); });
 t(function() use ($s) { $s->c[2] = 'three'; $s->c[] = 'four'; $s->c[0]['z'] = 'zz'; return $s->asXML(); });
 t(function() use ($s) { $s->c[9] = 'ten'; return $s->asXML(); });
 t(function() use ($s) { $s->c[-1] = 'neg'; });
 t(function() use ($s) { $s->c[7]->foo = 'neg'; return $s->asXML();});
 t(function() use ($s) { $s->c[1]->foo->bar = 'neg'; return $s->asXML();});
 t(function() use ($s) { unset($s->c[0]); return $s->asXML(); });
 t(function() use ($s) { unset($s->c[1]->foo); return $s->asXML(); });
 t(function() use ($s) { $s[] = 'x'; });
 t(function() use ($s) { $s[]->x = 'x'; });
 t(function() use ($s) { $s[null] = 'x'; });
 t(function() use ($s) { $s[''] = 'x'; });
 t(function() use ($s) { $s[' '] = 'x'; });
 t(function() use ($s) { $s['q'] = []; });
 t(function() use ($s) { $s['q'] = new stdClass; });
 t(function() use ($s) { $s['q'] = $s->d; return $s->asXML(); });
 t(function() use ($s) { return $s[[]]; });
 t(function() use ($s) { return $s[new stdClass]; });
 t(function() use ($s) { return isset($s[[]]); });
 t(function() use ($s) { unset($s[new stdClass]); });
 t(function() use ($s) { return $s[1.5]; });
 t(function() use ($s) { return $s[true]; });
 t(function() use ($s) { return $s[null]; });
 t(function() use ($s) { return isset($s[null]); });
 t(function() use ($s) { $a = $s->attributes(); return [(string)$a[0], isset($a[0]), isset($a[9]), $a[9], (string)$a['q']]; });
 t(function() use ($s) { $a = $s->attributes(); $a[] = 'x'; });
 t(function() use ($s) { $a = $s->attributes(); $a[]->foo = 'x'; });
 t(function() use ($s) { $a = $s->attributes(); $a['xx'] = 'x'; unset($a['b']); return $s->asXML(); });
 t(function() use ($s) { $y = &$s['q']; $y = 'ref'; return $s->asXML(); });
 t(function() use ($s) { $s['q'][] = 'ref'; });
 t(function() use ($s) { $s['q']['k'] = 'ref'; });
 t(function() use ($s) { $s['none']['k'] = 'ref'; });
 t(function() use ($s) { [$p, $q] = $s->c; return [(string)$p, (string)$q]; });
 t(function() use ($s) { ['q' => $p] = $s; return (string)$p; });
 t(function() use ($s) { return array_key_exists('q', $s); });
 t(fn() => $s instanceof ArrayAccess);
 t(fn() => count($s));
 t(fn() => array_values(class_implements($s)));
 t(fn() => (function(ArrayAccess $x) { return 'ok'; })($s));
 t(fn() => $s->offsetGet('q'));
 t(fn() => (string)(new ReflectionMethod('SimpleXMLElement', '__debugInfo'))->getReturnType());
}
t(fn() => new SimpleXMLElement("a\0b"));
t(fn() => new SimpleXMLElement("a\0b", 0, true));
t(fn() => (new ReflectionClass('SimpleXMLElement'))->newInstanceWithoutConstructor()['a']);
t(fn() => isset((new ReflectionClass('SimpleXMLElement'))->newInstanceWithoutConstructor()['a']));
t(fn() => simplexml_load_string('<a/>', 'Nope'));
t(fn() => simplexml_load_string('<a/>', []));
t(fn() => simplexml_load_string('<a/>', 5));
t(fn() => simplexml_import_dom(new DOMDocument, 'stdClass'));
t(fn() => simplexml_import_dom(new DOMDocument, new stdClass));
