<?php
// XMLReader's properties are declared, virtual and read-only by their handlers
ob_start(fn ($out) => str_replace([__DIR__ . '/', dirname(__DIR__) . '/'], ['', 'ext/'], $out));
chdir('/');
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
class MyR extends XMLReader { public $extra = 3; }
class MyG extends XMLReader { function __get($n) { return "magic $n"; } }
foreach (['XMLReader', 'MyR', 'MyG'] as $c) {
 $r = new $c;
 t(fn() => $r); t(fn() => $r->nodeType); t(fn() => isset($r->nodeType)); t(fn() => $r->name); t(fn() => empty($r->name)); t(fn() => isset($r->value));
 t(fn() => $r->XML('<a b="c"><d/>t</a>')); 
 $r->read();
 t(fn() => $r); t(fn() => [$r->nodeType, $r->name, $r->depth, $r->hasAttributes, $r->isEmptyElement, $r->value]);
 t(function() use ($r) { $r->nodeType = 4; }); t(function() use ($r) { $r->nodeType++; }); t(function() use ($r) { unset($r->nodeType); });
 t(function() use ($r) { $r->zz = 4; return $r->zz; }); t(function() use ($r) { $x = &$r->nodeType; $x = 9; return $r->nodeType; });
 t(function() use ($r) { $r->nodeType ??= 4; return $r->nodeType; });
 t(fn() => $r->undefinedThing);
 t(fn() => get_object_vars($r)); t(fn() => (array)$r); t(fn() => property_exists($r, 'nodeType')); t(fn() => array_keys(get_class_vars($c)));
 t(fn() => json_encode($r)); t(fn() => serialize($r)); t(function() use ($r) { foreach ($r as $k => $v) echo "$k\n"; });
 t(fn() => var_export($r, true)); t(fn() => clone $r);
 t(fn() => unserialize('O:' . strlen($c) . ':"' . $c . '":0:{}'));
}
t(fn() => (string)new ReflectionProperty('XMLReader', 'nodeType'));
t(fn() => (new ReflectionProperty('XMLReader', 'nodeType'))->getValue($r));
t(fn() => count((new ReflectionClass('XMLReader'))->getProperties()));
$w = new XMLWriter; t(fn() => serialize($w)); t(fn() => unserialize('O:9:"XMLWriter":0:{}')); t(fn() => unserialize('C:9:"XMLReader":0:{}'));
