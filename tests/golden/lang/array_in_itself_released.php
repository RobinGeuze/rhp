<?php
// Dropping what holds a cycle makes it a possible root, though a run saw it alive.
ob_start(fn ($out) => str_replace(__DIR__ . '/', '', $out));
class N { public $a; public static $s = []; public $r; function __destruct() { $GLOBALS['c']++; } }
function rounds($what, $f) {
    $GLOBALS['c'] = 0;
    $m = memory_get_usage();
    for ($i = 0; $i < 60; $i++) { $f(); }
    gc_collect_cycles();
    echo $what, ': ', $GLOBALS['c'], ' destroyed, ', memory_get_usage() - $m < 200000 ? 'freed' : 'kept', "\n";
}
rounds('own element', function () { $o = new N; $o->a = [str_repeat('x', 10000)]; $u = &$o->a; $o->a['x'] = $u; unset($u); gc_collect_cycles(); $o = null; });
rounds('nested', function () { $o = new N; $o->a = [str_repeat('x', 10000)]; $u = &$o->a; $o->a['x'][0] = $u; unset($u); gc_collect_cycles(); $o = null; });
rounds('outer array', function () { $o = [[str_repeat('x', 10000)]]; $u = &$o[0]; $o[0]['x'] = $u; unset($u); gc_collect_cycles(); $o = null; });
rounds('with an object', function () { $o = new N; $p = new N; $u = &$o->a; $o->a = [$p]; $o->a['x'] = $u; unset($u, $p); gc_collect_cycles(); $o = null; });
foreach (['static', 'property', 'global'] as $w) {
    $h = new stdClass;
    rounds("reference in a $w", function () use ($w, $h) {
        (function () use ($w, $h) {
            $o = new N; $o->r = str_repeat('x', 10000); $o->a['k'] = [$o]; $b = $o->a; $t = &$b['k'];
            match ($w) { 'static' => N::$s = [$b], 'property' => $h->p = [$b], 'global' => $GLOBALS['gl'] = [$b] };
        })();
        gc_collect_cycles();
        match ($w) { 'static' => N::$s = [], 'property' => $h->p = [], 'global' => $GLOBALS['gl'] = [] };
    });
}
$wm = new WeakMap;
rounds('WeakMap, the key goes', function () use ($wm) { $o = new stdClass; $n = new N; $a = ['n' => $n]; $n->r = &$a; $wm[$o] = $a; unset($a, $n); gc_collect_cycles(); unset($o); });
rounds('WeakMap, unset', function () use ($wm) { $o = new stdClass; $n = new N; $n->r = $n; $wm[$o] = $n; unset($n); gc_collect_cycles(); unset($wm[$o]); });
rounds('WeakMap, replaced', function () use ($wm) { $o = new stdClass; $n = new N; $n->r = $n; $wm[$o] = $n; unset($n); gc_collect_cycles(); $wm[$o] = 1; });
rounds('WeakMap itself', function () { static $o = new stdClass; $wm = new WeakMap; $n = new N; $n->r = $n; $wm[$o] = $n; unset($n); gc_collect_cycles(); });
rounds("a closure's object", function () { $n = new N; $n->r = $n; $f = Closure::bind(function () {}, $n); unset($n); gc_collect_cycles(); $f = null; });
rounds("a closure's static", function () { $f = function () { static $s; $s ??= (function () { $n = new N; return $n->r = $n; })(); }; $f(); gc_collect_cycles(); $f = null; });
