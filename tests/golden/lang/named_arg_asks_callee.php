<?php
// The callee is asked about a named argument when it is sent: `__invoke` of a
// closure, a name it does not take or has already, what a fetch frees, the
// class before `::`, and calls with thousands of arguments.
set_error_handler(function ($n, $m) { echo "[$m]\n"; return true; });
class K {
  public $p; public $n = 7;
  function m($a, $b = 0) {} static function s($a, $b = 0) {} function __construct($a = 0) {}
  private function priv(&$a) {}
}
class M {
  function __call($n, $a) { echo "call $n ", json_encode($a), "\n"; }
  static function __callStatic($n, $a) { echo "static $n ", json_encode($a), "\n"; }
  private function hidden(&$a) {} private static function shidden(&$a) {}
}
class D {
  public $o; public $arr = ['k' => 1]; static $s = 4; static $z = null; static $list = ['k' => 1]; const X = 'c';
  function __construct(public $n) { echo "+$n "; } function __destruct() { echo "~{$this->n} "; }
}
function U(&$a, $b = 0, &...$r) { $a = 'W'; foreach ($r as &$x) $x = 'w'; }
function p($s) { echo "$s "; return $s; }
function d($n) { return new D($n); }
function t($f) { try { $f(); } catch (Error $e) { echo get_class($e), ': ', $e->getMessage(), "\n"; } }

echo "-- __invoke\n";
function invoke($h) {
  $i = '__invoke'; $n = 'dyn'; $o = new stdClass; $o->f = $h;
  $x = 'old'; $h->__invoke(a: $x); $h->__invoke(a: $un1); $h->__INVOKE($x2, c: $un2); echo json_encode([$x, $un1, $x2, $un2]), "\n";
  $h->$i(a: $un3); $h->$i($un4); $h->$i($e1['k']); $h->$i($e2[]); $h->$i(a: $e3['k']); $o->f->__invoke(a: $un5);
  echo json_encode([$un3, $un4, $e1, $e2, $e3, $un5]), "\n";
  $h->__invoke($e4['k']); $h->__invoke($e5[]); $h->__invoke(a: $o->p); $h->__invoke(a: $$n); $h->__invoke(b: 1, a: $e6['k']);
  echo json_encode([$e4, $e5, $o->p, $dyn, $e6]), "\n";
  $h->__invoke(...[], a: $un6); $h->__invoke(...['b' => 1], a: $e7['k']); $h->__invoke($un7, ...[1]); $y = 1; $h->__invoke($y, b: $y = 5);
  echo json_encode([$un6, $e7, $un7, $y]), "\n";
}
invoke(function (&$a, $b = 0, &...$r) { $a = 'W'; foreach ($r as &$x) $x = 'w'; });
invoke(U(...));
$x = 'old'; $h = U(...); $h->__invoke(a: $x); echo $x, "\n";
$v = fn($a, $b = 0) => $a; echo json_encode($v->__invoke(a: $none)), "\n";

echo "-- names\n";
(function () {
  $h = function ($a, $b = 0) {}; $o = new K; $bf = preg_match(...); $sl = 'strlen'; $m = 'm'; $k = 'K'; $s = 's';
  t(fn() => $h(1, zz: $q)); t(fn() => $o->m(1, zz: $q)); t(fn() => $o->$m(1, zz: $q)); t(fn() => $k::s(1, zz: $q)); t(fn() => $k::$s(1, zz: $q));
  t(fn() => new $k(1, zz: $q)); t(fn() => $sl('a', zz: $q)); t(fn() => $bf('/a/', 'a', $x, c: $q)); t(fn() => $h->__invoke(1, zz: $q));
  t(fn() => $h(1, zz: $q, b: p('late'))); t(fn() => $h(1, zz: $q['k'])); t(fn() => $h(1, zz: $q->x)); t(fn() => $bf('/a/', 'a', zz: $q['k']));
  t(fn() => $h(1, a: $q)); t(fn() => $bf('/a/', 'a', pattern: $q)); t(fn() => $h(...['a' => 1], a: $q)); t(fn() => $h(zz: p('sent')));
  t(fn() => nofn(zz: $q)); t(fn() => $o->priv(zz: $q)); t(fn() => $o->priv(a: $q)); t(fn() => $o->none(zz: $q)); t(fn() => (new M)->foo(1, zz: $q));
  t(fn() => (new M)->hidden(zz: $q)); t(fn() => M::shidden(zz: $q)); t(fn() => M::none(zz: $q));
})();

echo "-- freed when fetched\n";
$f = 'U'; $g = fn($a, $b = 0) => p('g'); $n = 'nope';
foreach ([
  fn() => $f(d(1)->o, p(2)), fn() => $f((d(1)->o), p(2)), fn() => $f((d(1)->arr['k']), p(2)), fn() => $f(a: (d(1)->o), b: p(2)),
  fn() => $g(d(1)->o, p(2)), fn() => $g(a: d(1)->arr['k'], b: p(2)),
  fn() => d(1)::$nope ?? p('rhs'), fn() => d(1)::$z ?? p('rhs'), fn() => d(1)::$s ?? p('rhs'), fn() => isset(d(1)::$s) && p('x'), fn() => empty(d(1)::$z) && p('x'),
  fn() => d(1)::$list[p('zz')] ?? p('rhs'), fn() => d(1)::$s = p('v'), fn() => d(1)::$s .= p('v'), fn() => d(1)::$z ??= p('v'), fn() => d(1)::$s . p(3),
  fn() => d(1)::$$n ?? p('rhs'), fn() => d(1)::{p('X')}, function () { unset(d(1)::$list['k']); p('u'); }, fn() => [d(1)::$z ?? 0, p('a')],
] as $i => $c) { echo "[$i] "; $r = $c(); echo '=', json_encode($r), "\n"; }

echo "-- many\n";
function v(...$a) { return count($a) . ' ' . md5(json_encode($a)); }
function r(&...$a) { foreach ($a as &$x) $x = 'r'; return count($a); }
class V { function m(...$a) { return v(...$a); } }
$f = 'v'; $g = 'r'; $o = new V; $x = 5; $W = []; for ($i = 0; $i < 7000; $i++) $W[$i] = ['x' => [5 => $i]];
$list = implode(',', array_map(fn($i) => "\$W[$i]['x'][\$x]", range(0, 6999)));
echo eval("return \$f($list);"), "\n", eval("return \$o->m($list);"), "\n", eval("return v($list);"), "\n";
echo eval("return \$g($list);"), ' ', json_encode([$W[0], $W[6999]]), "\n";
$x = ['a' => ['b' => ['c' => ['d' => ['e' => ['f' => 1]]]]]];
$list = implode(',', array_fill(0, 4096, "\$x['a']['b']['c']['d']['e']['f']"));
echo eval("return \$f($list);"), "\n", eval("return \$o->m($list);"), "\n", eval("return \$g($list);"), json_encode($x), "\n";
