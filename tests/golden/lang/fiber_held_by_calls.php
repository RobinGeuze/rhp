<?php
// The collector sees what calls hold of a fiber suspended in them.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
$w = [1];
class B { public $f; function m($x) { Fiber::suspend(); } }
class F extends FilterIterator { public $f; function accept(): bool { Fiber::suspend(); return true; } }
class S extends SplObjectStorage { public $f; function getHash($o): string { Fiber::suspend(); return 'x'; } }
class H extends SplMinHeap { public $f; function compare($a, $b): int { Fiber::suspend(); return 1; } }
class A2 extends ArrayObject { public $f; }
function t($name, $o, $call) {
    $w = WeakReference::create($o);
    $f = new Fiber(static function () use ($o, $call) { $call($o); });
    $o->f = $f;
    $f->start();
    $s = $f->isSuspended();
    unset($o, $f, $call);
    $n = gc_collect_cycles();
    echo $name, ' ', var_export($s, true), ' ', $n, ' ', var_export($w->get() === null, true), "\n";
}
t('user', new B, static function ($o) { $o->m(1); });
t('filter', new F(new ArrayIterator([1, 2])), static function ($o) { $o->rewind(); });
t('foreach filter', new F(new ArrayIterator([1, 2])), static function ($o) { foreach ($o as $x); });
t('iterator_to_array', new F(new ArrayIterator([1, 2])), static function ($o) { iterator_to_array($o); });
t('storage', new S, static function ($o) { $o[new stdClass] = 1; });
$h = new H; $h->insert(1);
t('heap', $h, static function ($o) { $o->insert(2); }); unset($h);
t('heap2', new H, static function ($o) { $o->insert(2); $o->insert(3); });
t('uasort', new A2([3, 1, 2]), static function ($o) { $o->uasort(static function ($a, $b) { Fiber::suspend(); return 0; }); });
t('call_user_func', new B, static function ($o) { call_user_func([$o, 'm'], 1); });
t('array call', new B, static function ($o) { [$o, 'm'](1); });
t('first class', new B, static function ($o) { ($o->m(...))(1); });
t('array_map', new B, static function ($o) { array_map([$o, 'm'], [1]); });
t('array_map closure', new B, static function ($o) { array_map(function ($x) use ($o) { $o->m($x); }, [1]); });
t('usort', new B, static function ($o) { $a = [1, 2]; usort($a, function ($x) use ($o) { $o->m($x); return 0; }); });
t('reflection', new B, static function ($o) { (new ReflectionMethod('B', 'm'))->invoke($o, 1); });
t('gen', new B, static function ($o) { foreach ((function () use ($o) { yield 1; $o->m(1); })() as $x); });
t('gen m', new B, static function ($o) { $g = (function () use ($o) { yield 1; $o->m(1); })(); $g->next(); });
t('ob', new B, static function ($o) { array_walk($GLOBALS['w'], function ($x) use ($o) { $o->m($x); }); });
t('foreach first', new B, static function ($o) { foreach ((function () use ($o) { $o->m(1); yield 1; })() as $x); });
function d($o) { yield from (function () use ($o) { yield 1; $o->m(1); })(); }
t('delegate', new B, static function ($o) { foreach (d($o) as $x); });
class P extends DOMXPath { public $f; }
$d = new DOMDocument; $d->loadXML('<r/>');
t('xpath', new P($d), static function ($o) { $o->registerNamespace('php', 'http://php.net/xpath'); $o->registerPhpFunctions('pause'); $o->query('php:function("pause")'); });
function pause() { Fiber::suspend(); return 'x'; }
