<?php
// XMLReader::open() and XML(): static methods with an instance form (php's get_method handler)
function t($f) { try { $r = $f(); var_dump($r instanceof XMLReader ? get_class($r) : $r); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; foreach ($e->getTrace() as $f) echo '  ', $f['class'] ?? '', $f['type'] ?? '', preg_replace('/closure:.*/', 'closure', $f['function']), "\n"; } }
class S extends XMLReader { function o($x) { return parent::XML($x); } function o2($x) { return $this->XML($x); } function o3($x) { return self::XML($x); } function o4($x) { return static::XML($x); } }
class O extends XMLReader { static function open($a, $b = null, $c = 0) { return 'own'; } }
class C extends XMLReader { function __call($n, $a) { return "call $n"; } static function __callStatic($n, $a) { return "cs $n"; } }
$x = '<a><b/></a>';
foreach (['XMLReader', 'S', 'C'] as $c) { $r = new $c;
 t(fn() => $r->XML($x)); t(fn() => $r->read()); t(fn() => $r->name);
 t(fn() => $r->xml(source: $x, flags: LIBXML_NOBLANKS)); t(fn() => [$r, 'XML']($x)); t(fn() => call_user_func([$r, 'XML'], $x)); t(fn() => call_user_func_array([$r, 'XML'], ['source' => $x]));
 t(fn() => $r::XML($x)); t(fn() => $c::XML($x)); t(fn() => [$c, 'XML']($x)); t(fn() => "$c::XML"($x)); t(fn() => call_user_func("$c::XML", $x)); t(fn() => $r?->XML($x));
 t(fn() => $r->XML(...)($x)); t(fn() => $c::XML(...)($x)); t(fn() => Closure::fromCallable([$r, 'XML'])($x));
 t(fn() => $r->XML()); t(fn() => $r->XML([])); t(fn() => $c::XML([])); t(fn() => $r->XML('')); t(fn() => $r->open('')); t(fn() => $r->open("a\0b")); t(fn() => $r->XML($x, "bad\0")); t(fn() => $r->XML($x, 'nope')); t(fn() => $r->open(1.5, null, 'z')); t(fn() => $r->XML(bogus: 1)); t(fn() => $r->XML($x, null, 0, 1)); t(fn() => $c::XML());
 t(fn() => $r->nope()); t(fn() => $c::nope()); t(fn() => method_exists($r, 'open')); t(fn() => method_exists($r, '__open')); t(fn() => is_callable([$r, 'open'])); t(fn() => is_callable([$c, 'XML'])); t(fn() => is_callable([$r, 'nope']));
}
$s = new S; t(fn() => $s->o($x)); t(fn() => $s->read()); t(fn() => $s->o2($x)); t(fn() => $s->read()); t(fn() => $s->o3($x)); t(fn() => $s->o4($x));
t(fn() => (new O)->open('q')); t(fn() => O::open('q')); t(fn() => (new O)->XML($x));
t(fn() => array_values(array_filter(get_class_methods('XMLReader'), fn($m) => $m[0] === '_' || $m === 'open' || $m === 'XML')));
t(fn() => count(get_class_methods('XMLReader'))); t(fn() => (string)new ReflectionMethod('XMLReader', 'open'));
t(fn() => @(new ReflectionMethod('XMLReader', 'XML'))->invoke(new XMLReader, $x)); t(fn() => @(new ReflectionMethod(new XMLReader, 'XML'))->invoke(null, $x));
t(function() { $r = new XMLReader; $f = [$r, 'XML']; $m = 'xMl'; return $r->$m('<z/>') && $r->read() ? $r->name : 0; });
$r = new XMLReader; echo implode(',', array_map(fn($x) => $r->XML($x) ? 'y' : 'n', ['<a/>', '<b/>'])), "\n";
t(function() { $r = new XMLReader; $f = [$r, "XML"](...); return $f("<q/>") && $r->read() ? $r->name : 0; });
