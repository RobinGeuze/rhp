<?php

// `return $x;` of an undefined variable warns, and once more after a return
// type was checked against it.
ini_set('include_path', '.'); error_reporting(-1); set_error_handler(function($n,$m){ echo "[$m]"; return true; });
function a(): mixed { return $x; }
function b(): ?int { return $x; }
function b2(): int { return $x; }
function c() { eval('$y=1;'); return $x; }
function d() { $n='x'; $r = isset($$n); return $x; }
function e() { $z = &$x; unset($z); unset($x); return $x; }
function f() { include 'data:,<?php $q=1;'; return $x; }
function g() { $f = function () use (&$x) { unset($x); }; $f(); return $x; }
function h() { foreach ([] as $x); return $x; }
function i() { try { return $x; } finally { echo 'f'; } }
function j($a) { unset($a); return $a; }
function &k() { static $s; return $s; }
function l() { global $nonexist; return $nonexist; }
function m() { return ($x); } function n() { return @$x; } function o() { return $x ?? $y; } function p() { return $x = $y; } function q() { return $this ?? null; }
function r(): void { $x; } function s() { return $_NOPE; } function t() { return $_SESSION; } function t2(): ?array { return $_SESSION; }
class M { static function a() { return $x; } function b() { return $x; } function c(): static|null { return $x; } }
foreach (['a','b','b2','c','d','e','f','g','h','i','k','l','m','n','o','p','q','r','s','t','t2'] as $f) { echo "$f: "; for ($i=0;$i<3;$i++) try { echo json_encode($f()), ' '; } catch (Error $e) { echo $e->getMessage(); } echo "\n"; }
for ($i=0;$i<3;$i++) { $v = a(); $v = m(); m(); $v = j(1); var_dump($v); $v = M::a(); $o = new M; $v = $o->b(); $v = $o->c(); $v = c(); $v = t(); t(); $v = [m(), 1]; $v = s(); }
$cl = fn() => $u; $c2 = function () { return $u; }; for ($i=0;$i<3;$i++) { $v = $cl(); $v = $c2(); $c2(); array_map($c2, [1]); }
function u(): ?int { try { return $x; } finally { echo 'f'; } }
function v(): ?int { try { return $x; } catch (Exception) { } }
u(); v();
