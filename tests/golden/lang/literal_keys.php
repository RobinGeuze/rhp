<?php
// Reads of elements by a literal key, from everything that can stand before
// the bracket.
set_error_handler(function ($n, $m) { echo "[$m]\n"; return true; });
class D { function __construct(public $n) {} function __destruct() { echo "~$this->n "; } }
class Off implements ArrayAccess {
    function offsetExists($k): bool { echo "exists(", var_export($k, true), ") "; return $k !== 'no'; }
    function offsetGet($k): mixed { echo "get(", var_export($k, true), ") "; return $k === 'null' ? null : ['in' => $k]; }
    function offsetSet($k, $v): void {}
    function offsetUnset($k): void {}
}
class P { public $a = ['k' => 'v', 'n' => null, 5 => 'five']; public static $s = ['k' => ['l' => 'deep']]; public $o; }
function show(...$v) { echo json_encode($v), "\n"; }
function f() {
    $a = ['k' => 1, 'n' => null, '7' => 'seven', '' => 'empty', 0 => 'zero', 1 => 'one', 'd' => ['e' => ['f' => 2]]];
    show($a['k'], $a["7"], $a[7], $a[''], $a[null], $a[0], $a[1.0], $a[true], $a['d']['e']['f']);
    show($a['x'] ?? 'dflt', $a['n'] ?? 'was null', $a['d']['x']['f'] ?? 'no', $a['k']['z'] ?? 'int');
    show(isset($a['k']), isset($a['n']), isset($a['x']), isset($a['d']['e']['f']), isset($a['d']['q']['f']), empty($a['']), empty($a['x']));
    show($a['x'], $a[99], $a['d']['x']['y']);
    show($a[isset($a['k']) ? 'k' : 'n'], $a[$a['x'] ?? 'k']);
    $r = &$a['k']; $r = 10;
    show($a['k'], "in $a[k] and {$a['d']['e']['f']} $a[7]");
    show($undef['k'], $undef['k'] ?? 'unset', isset($undef['k']));
    $s = 'string';
    show($s[0], $s['1'], $s[-1], isset($s[9]), isset($s['k']), isset($s['1']), $s[9] ?? 'off');
    try { show($s['k']); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
    show($s[9]);
    foreach ([null, 5, true, 1.5] as $v) show($v['k'], $v[0] ?? 'none', isset($v['k']));
    $o = new Off;
    show($o['k'], $o['k']['in'], $o['no'] ?? 'absent', $o['null'] ?? 'nul', isset($o['k']), isset($o['no']['in']), isset($o['k']['in']));
    try { $d = new P; show($d['k']); } catch (Error $e) { echo $e->getMessage(), "\n"; }
    $p = new P;
    show($p->a['k'], $p->a[5], isset($p->a['n']), $p->a['n'] ?? 'nul', $p->o['k'], $p->o?->x['k'], P::$s['k']['l'], isset(P::$s['k']['m']));
    show([new D('t1'), 5][1], [new D('t2')][0]->n, ['k' => new D('t3')]['k']->n);
    echo mk('a')['x'] ?? 'none', ' ', mk('b')['k']->n, ' ', isset(mk('c')['k']) ? 'set' : 'unset', "\n";
    show(strlen(mk('e')['k']->n), $a[
        'missing'
    ]);
}
function mk($n) { return ['k' => new D($n)]; }
f();
