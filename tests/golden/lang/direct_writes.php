<?php
// Writes to elements and properties, and joined strings, that take one
// step when nothing is in the way, and what is in the way.
set_error_handler(function ($n, $m) { echo "[$m]\n"; return true; });
class D { public function __construct(public $n) {} public function __destruct() { echo "~$this->n "; } }
class P {
    public $a = ['x' => 1];
    public array $typed = [];
    public int $n = 1;
    public ?int $m = null;
    public string $s = 'a';
    public $u = 5;
    public readonly array $ro;
    private $hidden = [];
    public array $hooked = [1] { get => $this->hooked; set { $this->hooked = $value; } }
    public private(set) array $mine = [];
    function __construct() { $this->ro = [1]; }
    function own() { $this->hidden['k'] = 1; $this->hidden[] = 2; $this->mine[] = 3; return $this->hidden; }
    function __get($n) { echo "get $n "; return [1]; }
}
class Offsets implements ArrayAccess {
    public $d = [];
    function offsetExists($o): bool { echo "exists "; return isset($this->d[$o]); }
    function offsetGet($o): mixed { echo "get "; return $this->d[$o] ?? null; }
    function offsetSet($o, $v): void { echo "set "; if ($o === null) $this->d[] = $v; else $this->d[$o] = $v; }
    function offsetUnset($o): void {}
}
function attempt(callable $f) {
    try { $r = $f(); echo json_encode($r), "\n"; } catch (Throwable $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; }
}
// Keys.
attempt(function () { $a = []; $a['1'] = 'int'; $a['01'] = 's'; $a[1.7] = 'f'; $a[true] = 't'; $a[null] = 'n'; $a[] = 'next'; return $a; });
attempt(function () { $a = []; $a[$nope] = 1; $k = 'k'; $r = &$k; $a[$r] = 2; $a[$k] .= 'x'; return $a; });
attempt(function () { $a = []; $a[[]] = 1; });
attempt(function () { $a = [PHP_INT_MAX => 1]; $a[] = 2; });
attempt(function () { $a = [1]; $a['z'] += 1; $a['y'] .= 'q'; return $a; });
attempt(function () { $a = [1]; $a[0] = $gone; return $a; });
attempt(function () { $new['x'] = 1; $list[] = 2; $n = null; $n['a'] = 3; $f = false; $f[] = 4; return [$new, $list, $n, $f]; });
attempt(function () { $s = 'abc'; $s[1] = 'X'; $s[5] = 'Y'; return $s; });
attempt(function () { $i = 5; $i[0] = 1; return $i; });
// Shared and referenced arrays.
attempt(function () { $a = [1, 2]; $b = $a; $b[0] = 9; $b[1] += 5; $a[] = $a; return [$a, $b]; });
attempt(function () { $a = [1, 2]; $r = &$a[0]; $b = $a; $b[0] = 9; $b[0] += 1; $b[1] .= 'z'; return [$a, $b]; });
attempt(function () { $a = [1, 2, 3]; foreach ($a as $k => &$v) { if ($k < 2) $a[] = $k; $a[$k] *= 2; $v++; } return $a; });
attempt(function () { $a = [1, 2]; foreach ($a as $k => $v) { $a[$k] = $v * 2; $a[] = $v; } return $a; });
// Results that are used.
attempt(function () { $a = []; $b = $a['x'] = 5; $c = ($a['y'] = 'y') . '!'; $d = $a['x'] += 2; return [$a, $b, $c, $d]; });
// Overflow and other kinds.
attempt(function () { $a = [PHP_INT_MAX, 1.5, '3', null, true, 'q']; $a[0] += 1; $a[1] += 1; $a[2] += 1; $a[3] += 1; $a[4] += 1; $a[1] .= 'x'; $a[5] .= 7; $a[2] -= 1; $a[2] |= 8; $a[2] &= 12; return $a; });
attempt(function () { $a = ['q']; $a[0] += 1; });
// Properties.
attempt(function () { $p = new P; $p->a['x'] = 2; $p->a[] = 3; $p->typed['k'] = 1; $p->n += 4; $p->m = 1; $p->m += 1; $p->s .= 'b'; $p->u -= 1; $p->own(); return $p; });
attempt(function () { $p = new P; $p->n .= 'x'; });
attempt(function () { $p = new P; $p->n = PHP_INT_MAX; $p->n += 1; });
attempt(function () { $p = new P; $p->ro[] = 1; });
attempt(function () { $p = new P; $p->hooked[] = 1; });
attempt(function () { $p = new P; $p->mine[] = 1; });
attempt(function () { $p = new P; $p->hidden['k'] = 1; return $p->own(); });
attempt(function () { $p = new P; unset($p->u); $p->u['k'] = 1; });
attempt(function () { $p = new P; $r = &$p->n; $p->n += 1; $r .= 'x'; });
attempt(function () { $o = new Offsets; $o['a'] = 1; $o[] = 2; $o['a'] += 5; $o['b'] .= 'x'; $p = new P; $p->a = $o; $p->a['c'] = 3; return $o->d; });
attempt(function () { $o = new stdClass; $o->list['a'] = 1; $o->list[] = 2; $o->n += 1; $o->list['a'] += 1; return $o; });
// What a write releases goes after the new value is there.
function order() {
    $a = ['k' => new D('old')]; $a['k'] = new D('new'); echo "set ";
    $a['k'] = 1; echo "over ";
    $a[] = new D('last'); $a = 0; echo "end\n";
    $p = new P; $p->a['d'] = new D(1); $p->a['d'] = new D(2); echo "| ";
    $p->a['d'] = null; echo "\n";
}
order();
function self_holding() { $a = []; $a['self'] = &$a; $a['x'] = new D('cycle'); unset($a); echo gc_collect_cycles() > 0 ? "collected\n" : "none\n"; }
self_holding();
// Joined strings.
class T { function __construct(private $s) {} function __toString() { echo "($this->s)"; return $this->s; } }
function join_all($a, $b, $n, $f, $o) {
    echo "$a-$b", '|', "$a$b$n", '|', $a . 'x' . $n . 'y' . $n . 'z' . $n . 'w' . $n, '|', "$a$f$b", '|', $a . $o . $b . $o, "\n";
    echo "$a$undefined$b" . $undefined, "\n";
    $s = $a . $a; $s = $s . $b . $s; $s .= "$a$s"; $s = "$s$s"; echo $s, "\n";
    $e = '' . '' . $GLOBALS['empty']; $one = "$e$GLOBALS[one]"; echo strlen($e), $one, "\n";
    $r = &$a; echo "$r$a" . $r . 1, "\n";
    $long = str_repeat('ab', 40000); echo strlen("$long$long" . 'x' . $long), md5($long . '-' . $long), "\n";
    $c = "$a" . 1 . 2 . 3 . 4 . 5 . $b . $b . $b . $b . $b . $b . $b . $b . $b; echo $c, "\n";
    $l = [1]; echo $a . $l . $b, "\n";
}
$empty = ''; $one = '1';
join_all('A', 'bee', -12, 1.5, new T('t'));
// In the global scope.
$g = ['n' => 1, 's' => 'x']; $g['n'] += 1; $g['s'] .= 'y'; $g[] = $one; $k = 'k'; $g[$k] = "$k$one"; $copy = $g; $g[$k] .= $k;
$ref = &$g['n']; $g['n'] = 7; $ref += 1; echo json_encode([$g, $copy]), "\n";
