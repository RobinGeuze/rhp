<?php
// What the cycle collector sees of a generator: the Closure its object holds,
// a fiber suspended in one of its methods however that was called, and that a
// method call or a loop makes it a possible root.
function strip_dir($s) { return str_replace(__DIR__ . '/', '', $s); }
ob_start('strip_dir');
class C {
    public $v;
    function __destruct() { echo '~C '; }
}
function inner() { yield 'foo'; Fiber::suspend(); }
function outer($c) { yield from inner(); }
function plain($c) { yield 1; yield 2; }
function withFinally($c) { try { yield 1; yield 2; } finally { echo 'F '; } }
function done($what) { echo gc_collect_cycles() > 0 ? 'collected' : 'none', " $what\n"; }
function roots($what) { static $was = 0; $n = gc_status()['roots']; echo $n - $was, " $what\n"; $was = $n; }

$c = new C;
$g = (function () use ($c) { yield 1; })();
$g->current();
$c->v = $g;
$g = $c = null;
done('a Closure\'s generator');

$c = new C;
$f = function () use ($c) { yield 1; };
$g = $f();
foreach ($g as $_);
$c->v = $g;
$f = $g = $c = null;
done('a finished one');

$calls = [
    'next(...) in a variable' => function ($g) { $n = $g->next(...); $n(); },
    'next(...)()' => function ($g) { $g->next(...)(); },
    'an array in a variable' => function ($g) { $n = [$g, 'next']; $n(); },
    'an array' => function ($g) { [$g, 'NEXT'](); },
    'a name' => function ($g) { $n = 'next'; $g->$n(); },
    'the method' => function ($g) { $g->next(); },
];
foreach ($calls as $what => $call) {
    $c = new C;
    $g = outer($c);
    $fiber = new Fiber(function () use ($g, $call) { $g->current(); $call($g); });
    $c->v = $fiber;
    $fiber->start();
    $fiber = $g = $c = null;
    done($what);
}

$c = new C;
$g = withFinally($c);
$g->current();
$c->v = $g;
$g = $c = null;
done('the generator is the first root');

$c = new C;
$g = withFinally($c);
foreach ($g as $_) break;
$c->v = $g;
$g = $c = null;
done('the same after a loop');

gc_collect_cycles();
roots('at first');
$g1 = plain(1);
roots('made');
$g1->current();
roots('current()');
$g1->next();
roots('next()');
$g2 = plain(1);
foreach ($g2 as $_);
roots('a loop');
$g3 = plain(1);
foreach ($g3 as $_) break;
roots('a loop left');

function trace() { try { $x = yield 1; echo "[$x]\n"; yield 2; } finally { debug_print_backtrace(); } }
function attempt($f) {
    try { var_dump($f()); } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n", $e->getTraceAsString(), "\n"; }
}
$g = trace();
$send = $g->send(...);
attempt(fn() => $send(4));
attempt(fn() => $send());
attempt(fn() => [$g, 'throw'](new Exception('x')));
attempt(fn() => [trace(), 'throw'](5));
attempt(fn() => [trace(), 'nope']());
