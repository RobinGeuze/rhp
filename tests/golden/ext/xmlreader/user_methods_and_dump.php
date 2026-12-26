<?php
// User methods named like rhp's own helpers, and what they do not reach.
class A extends XMLReader { private function __open() { return 'user'; } public function __XML($s) { return "user $s"; } }
class B extends XMLReader { public $extra = 5; function inside($s) { return $this->__XML($s); } }
class C extends XMLReader { function __call($n, $a) { return "call $n"; } }
function t($f) { try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }
function dump($o) { ob_start(); var_dump($o); echo preg_replace(['/#\d+/', '/string\(\d+\) ".*\/"/'], ['#N', 'DIR'], ob_get_clean()); }
$x = '<r a="1"/>';
$a = new A;
t(fn() => $a->open('data://text/xml,<q/>'));
t(fn() => $a->read() ? $a->name : null);
t(fn() => $a->XML($x));
t(fn() => $a->read() ? $a->name : null);
t(fn() => $a->__XML('arg'));
t(fn() => $a->__open());
$b = new B;
t(fn() => $b->__open('x'));
t(fn() => $b->__xml($x));
t(fn() => $b->inside($x));
t(fn() => is_callable([$b, '__open']));
t(fn() => is_callable([$a, '__XML']));
t(fn() => (new XMLReader)->__XML($x));
t(fn() => (new C)->__XML($x));
$f = $b->XML(...);
t(fn() => $f($x) && $b->read() ? $b->getAttribute('a') : null);
$r = new ReflectionFunction($f);
t(fn() => [$r->getName(), $r->getClosureScopeClass()?->name, $r->getClosureThis() === $b]);
// A reference nothing else holds is no reference in a dump.
$q = &$b->extra;
dump($b);
unset($q);
dump($b);
$d = new class extends DOMText { public $extra = 1; };
$q = &$d->extra;
unset($q);
echo str_contains(print_r($d, true), 'extra') ? 'shown' : 'missing', "\n";
ob_start();
var_dump($d);
echo str_contains(ob_get_clean(), '&int') ? 'reference' : 'value', "\n";
