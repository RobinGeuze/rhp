<?php
// A fiber suspended below a builtin: the arguments of that builtin count as
// used from outside, so a cycle through them alone is not collected.
class N { public $x; function __construct(public $n) {} function __destruct() { echo "~{$this->n} "; } }
function make($viaArg) {
    $n = new N($viaArg ? 'arg' : 'var');
    $f = $viaArg
        ? new Fiber(function () use (&$n) { $o = $n; $n = null; array_map(function ($v) { Fiber::suspend(); }, [$o]); })
        : new Fiber(function () use (&$n) { $o = $n; $n = null; Fiber::suspend(); });
    $n->x = $f;
    $f->start();
}
make(false); echo gc_collect_cycles() > 0 ? "collected" : "kept", "\n";
make(true); echo gc_collect_cycles() > 0 ? "collected" : "kept", "\n";
class M { public $f; function __destruct() { echo "~M "; } }
function only() {
    $m = new M;
    $m->f = new Fiber(function (M $m) { array_map(function ($v) { Fiber::suspend(); }, [$m]); });
    $m->f->start($m);
}
only(); echo gc_collect_cycles() > 0 ? "collected" : "kept", "\n";
function direct() {
    $f = null;
    $f = new Fiber(function () use (&$f) { array_map(fn() => Fiber::suspend(), [[$f]]); });
    $f->start();
}
direct(); echo gc_collect_cycles() > 0 ? "collected" : "kept", "\n";
echo "end\n";
