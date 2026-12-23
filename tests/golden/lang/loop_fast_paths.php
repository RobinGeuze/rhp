<?php
// The operations the dispatch loop does in place for plain operands, with
// the operands that must take the full path instead, and what moves the
// running frame between two instructions.
set_error_handler(function ($no, $msg) { echo "  [$no: $msg]\n"; return true; });
function show(...$v) { foreach ($v as $x) { echo str_replace("\n", ' ', var_export($x, true)), ' '; } echo "\n"; }

function arith() {
    $max = PHP_INT_MAX; $min = PHP_INT_MIN; $f = 1.5; $n = NAN; $s = '7'; $t = true; $z = null;
    show($max + 1, $min - 1, $max * 2, $max + 0, $min % -1, 7 % -3, -7 % 3, 1 << 63, 1 << 64, -1 >> 63, -1 >> 64);
    show($f + $f, $f - 1, 2 * $f, $f * $n, -$f + $f, 0.0 * -1.0, $s + 1, $s . 1, 1 . $s, 1 . 2, $t + $t, $z + 1);
    try { show(1 % 0); } catch (Error $e) { show($e->getMessage()); }
    try { show(1 << -1); } catch (Error $e) { show($e->getMessage()); }
    try { show([] + 1); } catch (Error $e) { show($e->getMessage()); }
    show($undef + 1, 1 - $undef, $undef . 'x', $f & 3, 'ab' ^ '  ', '12' | '3');
    $i = $max; $i++; show($i); $i = $min; --$i; show($i); $i = 5; $j = $i++ + ++$i; show($i, $j);
    $i = null; $i++; show($i); $i = null; $i--; show($i); $i = 'z'; $i++; show($i); $i = 1.5; $i--; show($i);
    $r = 1; $q = &$r; $q++; $r += 2; $x = $q * $r; show($r, $q, $x); $q = 'str'; show($r); $q = 3.5; $q = $q + $q; show($r);
    $undef2++; show($undef2);
}
function compare() {
    $v = [0, 1, -1, 1.0, 1.5, NAN, -0.0, '1', 'a', '', '0', null, true, false, [], [1]];
    foreach ($v as $i => $a) {
        $o = '';
        foreach ($v as $b) {
            $o .= ($a == $b ? '=' : '.') . ($a != $b ? '!' : '.') . ($a === $b ? 'i' : '.') . ($a !== $b ? 'n' : '.')
                . ($a < $b ? '<' : '.') . ($a <= $b ? 'l' : '.') . ($a > $b ? '>' : '.') . ($a >= $b ? 'g' : '.') . ($a <=> $b) . ' ';
        }
        echo $i, ': ', $o, "\n";
    }
    $o = new stdClass; $p = new stdClass; $c = fn() => 1; $d = $c; $r = &$o; $u = 1; $w = &$u;
    show($o === $o, $o === $p, $o == $p, $o !== $r, $c === $d, $c === fn() => 1, $c === $o, $o === null, $u === $w, $w === 1.0, $nope === null, $nope == 0, STDIN === STDIN);
}
function truth() {
    foreach ([0, 1, 0.0, -0.0, 0.1, NAN, '', '0', '0.0', ' ', null, [], [0], new stdClass, fn() => 1, true] as $v) {
        echo $v ? 'T' : 'F', !$v ? 'f' : 't', $v && 1 ? 'a' : '-', ($v ?: 'e') ? 'x' : 'y'; $r = &$v; echo $r ? 'T' : 'F', ' '; unset($r);
    }
    echo $undef ? 'T' : 'F', !$undef ? 'f' : 't', $undef ?? 'dflt', "\n";
    $n = null; $m = &$n; echo $n ?? 'null', $m ?? 'ref null', $n?->x ?? 'short', "\n";
}
class P { public $a = 1; public ?P $p = null; private $priv = 'pv'; public int $typed; public $arr = ['k' => ['j' => 2], 5 => 'five'];
    function __get($n) { echo "get($n)"; return $n === 'nul' ? null : $n; } function __isset($n) { echo "isset($n)"; return $n !== 'no'; }
    function own() { return [$this->priv, isset($this->priv), isset($this->typed), isset($this->p), $this->arr['k']['j'], $this->arr[5]]; } }
class A implements ArrayAccess { function offsetGet($o): mixed { echo 'g(', var_export($o, true), ')'; return null; } function offsetExists($o): bool { echo "e($o)"; return true; }
    function offsetSet($o, $v): void {} function offsetUnset($o): void {} }
function fetch() {
    $a = ['k' => 1, 5 => 2, 'n' => null, '08' => 3, -3 => 4, 1 => 5, '' => 6]; $k = 'k'; $r = &$a['r']; $r = 9; $ra = &$a; $five = '5'; $i = 5; $ri = &$i;
    show($a[$k], $a['5'], $a[$five], $a[$i], $a[$ri], $a['08'], $a[-3], $a['-3'], $a['r'], $ra['k'], $a[true], $a[1.7], $a[null]);
    show($a['zz'], $a[99], $a['zz'] ?? 'd', $a['n'] ?? 'dn', isset($a['n']), isset($a['k']), isset($a['5']), isset($a[$undef]), isset($a['r']), isset($ra['zz']), empty($a['n']));
    $s = 'hey'; $n = null; $int = 5; $pk = [10, 20]; unset($pk[0]);
    show($s[1], $s[-1], $s['1'], isset($s[9]), isset($s['x']), $n['x'], $int[0], isset($n[1]), $pk[1], $pk[0] ?? 'hole', isset($pk[0]));
    try { show($s['x']); } catch (Error $e) { show($e->getMessage()); }
    try { show($a[[]]); } catch (Error $e) { show($e->getMessage()); }
    show($a[$nokey], (function () { return [1, 2, 3]; })()[2], [new P][0]->a);
    $o = new P; $ro = &$o;
    show($o->a, $ro->a, $o->p, $o->priv, $o->magic, $o->own(), isset($o->no), isset($o->yes), isset($o->p), $o->p->a, (new P)->a, $o->nul ?? 'dm');
    try { show($o->typed); } catch (Error $e) { show($e->getMessage()); }
    $w = new A; show($w['q'], isset($w['q']), $w['q'] ?? 'da'); show($n->x, $n?->x, isset($n->x));
}
function typed_refs() { $o = new P; $o->typed = 1; $r = &$o->typed; $r = '5'; show($o->typed); $r++; show($o->typed); try { $r = 'x'; } catch (TypeError $e) { show($e->getMessage()); } show($r); $x = $r = 7.0; show($x, $r); }
// The frame moves: deep recursion between two uses of a register, callbacks
// that recurse, a handler that recurses during an operator, generators.
function deep($n) { $a = $n; $b = $a * 2; $r = $n ? deep($n - 1) : 0; return $r + $a + $b - $n; }
class S { function __toString(): string { return 'S' . deep(300); } function __destruct() { echo '~', deep(200), ' '; } }
function moves() {
    $x = 3; $y = deep(500); show($x + $y);
    $l = [3, 1, 2]; usort($l, function ($a, $b) { deep(100); return $a <=> $b; }); show($l, $x);
    $s = new S; $t = 'a' . $s . 'b'; show($t, $x + 1); $s = null; $x++; show($x);
    $m = array_map(function ($v) use (&$x) { $x += $v; return deep($v); }, [1, 2, 3]); show($m, $x);
    $g = (function () { $i = 0; while (true) { $got = yield $i++; if ($got) { $i += $got; deep(150); } } })();
    $sum = 0; for ($i = 0; $i < 5; $i++) { $sum += $g->current(); $g->send($i); } show($sum, $i);
    $f = new Fiber(function ($a) { $b = $a + 1; $c = Fiber::suspend($b); $d = $b + $c; deep(120); return $d; });
    $v = $f->start(10); $v += 1; $f->resume($v); show($v, $f->getReturn());
    set_error_handler(function ($no, $msg) use (&$x) { $x = 100 + deep(80); return true; });
    $z = $undefined + 5; $x = $x + $z; show($z, $x); restore_error_handler();
    set_error_handler(function ($no, $msg) { throw new Exception($msg); });
    try { $z = 1; $z = $undefined < 5; } catch (Exception $e) { show($e->getMessage(), $z, $e->getLine()); }
    try { $a = []; $z = $a['q'] + 1; } catch (Exception $e) { show($e->getMessage(), $z, $e->getLine()); }
    restore_error_handler();
    $code = 'for ($i = 0, $acc = 0; $i < 3; $i++) { $acc += $i * $x; } $n1 = $n2 = $n3 = $n4 = $acc; return $n4 + 1;'; $x = 2; $e = eval($code); show($e, $acc, $i);
}
arith(); compare(); truth(); fetch(); typed_refs(); moves();
// Global scope: the variables are references to the symbol table.
$t = 0; for ($i = 0; $i < 5; $i++) { $t += $i; if ($t > 100) { break; } $GLOBALS['t'] = $t + 1; } show($t, $i);
function g() { global $t; $t++; $GLOBALS['i'] = 'set'; $GLOBALS['fresh'] = 1; } g(); show($t, $i, $fresh); $c = $t === $i; show($c, $i === 'set', !$t);
